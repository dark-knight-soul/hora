// Видео вместо обоев: проигрыватель Media Foundation, кадры которого забираются прямо в текстуру видеокарты.
use super::render::Gpu;
use crate::util::log;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use windows::core::{implement, Interface, BSTR};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

/// Приёмник событий проигрывателя: запоминает, загрузилось видео или случилась ошибка.
#[implement(IMFMediaEngineNotify)]
struct Notify {
    state: Arc<AtomicU32>, // 0 — грузится, 1 — готово, 2 — ошибка
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _param1: usize, _param2: u32) -> windows::core::Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32 || event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0 as u32 {
            let _ = self.state.compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst);
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.state.store(2, Ordering::SeqCst);
        }
        Ok(())
    }
}

pub(super) struct Video {
    pub(super) path: PathBuf,
    pub(super) engine: IMFMediaEngine,
    state: Arc<AtomicU32>,
    _manager: IMFDXGIDeviceManager,
    reported: std::cell::Cell<bool>,
    pub(super) seek: std::cell::Cell<Option<f64>>, // перемотать, как только видео загрузится
}

impl Video {
    pub(super) fn open(g: &Gpu, path: &Path) -> windows::core::Result<Video> {
        // SAFETY: MFStartup и MFShutdown идут парой: при ошибке открытия закрываем здесь, при успехе —
        // в Video::shutdown. open_started вызываем только после успешного MFStartup (это её условие).
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let r = Self::open_started(g, path);
            if r.is_err() {
                let _ = MFShutdown(); // парный к MFStartup
            }
            r
        }
    }

    /// Открыть видео (Media Foundation уже запущен).
    // SAFETY: вызывать только между MFStartup и MFShutdown. Внутри — вызовы через проверенные обёртки COM;
    // выходные значения — локальные переменные, результаты проверяются.
    unsafe fn open_started(g: &Gpu, path: &Path) -> windows::core::Result<Video> {
        {
            let mut token = 0u32;
            let mut mgr: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut token, &mut mgr)?;
            let mgr = mgr.ok_or_else(windows::core::Error::empty)?;
            mgr.ResetDevice(&g.d3d, token)?;
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
            let state = Arc::new(AtomicU32::new(0));
            let notify: IMFMediaEngineNotify = Notify { state: state.clone() }.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &mgr)?;
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine = factory.CreateInstance(0, &attrs)?;
            let setup = (|| -> windows::core::Result<()> {
                engine.SetMuted(true)?; // обои — без звука
                engine.SetLoop(true)?;
                engine.SetSource(&BSTR::from(path.to_string_lossy().as_ref()))?;
                engine.Play()
            })();
            if let Err(e) = setup {
                let _ = engine.Shutdown();
                return Err(e);
            }
            log(&format!("живые обои: видео {}", path.display()));
            Ok(Video {
                path: path.to_path_buf(),
                engine,
                state,
                _manager: mgr,
                reported: std::cell::Cell::new(false),
                seek: std::cell::Cell::new(None),
            })
        }
    }

    pub(super) fn failed(&self) -> bool {
        let bad = self.state.load(Ordering::SeqCst) == 2;
        if bad && !self.reported.replace(true) {
            // SAFETY: обычные вызовы COM у живого проигрывателя
            let code = unsafe { self.engine.GetError().map(|e| e.GetErrorCode()).unwrap_or(0) };
            log(&format!(
                "живые обои: видео не воспроизводится (код {code}) — возможно, нужен кодек: {}",
                self.path.display()
            ));
        }
        bad
    }

    /// Готов новый кадр? (S_OK — да, S_FALSE — тот же, что был)
    pub(super) fn new_frame(&self) -> bool {
        if self.state.load(Ordering::SeqCst) != 1 {
            return false;
        }
        if let Some(pos) = self.seek.take() {
            // SAFETY: обычный вызов COM у живого проигрывателя
            unsafe {
                let _ = self.engine.SetCurrentTime(pos);
            }
        }
        let mut pts = 0i64;
        // Зовём метод напрямую по таблице, а не через обёртку: обёртка не отличает S_OK («есть новый кадр»)
        // от S_FALSE («кадр тот же»), а нам нужна именно эта разница.
        // SAFETY: таблица методов и указатель взяты у живого объекта engine этого же типа; pts — локальная переменная
        let hr = unsafe { (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut pts) };
        hr.0 == 0
    }

    pub(super) fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0u32, 0u32);
        // SAFETY: w и h — локальные переменные, живые во время вызова
        unsafe {
            let _ = self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h));
        }
        (w, h)
    }

    pub(super) fn set_playing(&self, on: bool) {
        // SAFETY: обычные вызовы COM у живого проигрывателя
        unsafe {
            let _ = if on { self.engine.Play() } else { self.engine.Pause() };
        }
    }

    pub(super) fn shutdown(self) {
        // SAFETY: проигрыватель останавливаем до MFShutdown; MFShutdown — парный к MFStartup из open
        unsafe {
            let _ = self.engine.Shutdown();
            let _ = MFShutdown();
        }
    }
}
