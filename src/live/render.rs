// Рисование живых обоев в отдельном процессе: устройства видеокарты, вывод на каждый монитор
// (общая поверхность + цепочка кадров), кадры видео и эффектов, пауза, когда рабочего стола не видно.
use super::child::{tell, PARENT};
use super::desktop::{covered_monitors, on_battery, screen_locked};
use super::particles::Particles;
use super::proto::{drop_line, surf_line};
use super::video::Video;
use super::{Effect, Face, Mode, Settings};
use crate::util::log;
use std::path::PathBuf;
use windows::core::Interface;
use windows::core::BOOL;
use windows::Win32::Foundation::{HANDLE, HMODULE, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::MediaFoundation::{MFVideoNormalizedRect, MFARGB};
use windows_numerics::Matrix3x2;

/// Устройства видеокарты: Direct3D (для видео), Direct2D (рисование), DirectComposition (слои окон).
pub(super) struct Gpu {
    pub(super) d3d: ID3D11Device,
    pub(super) d2d: ID2D1DeviceContext,
    pub(super) media: IDXGIFactoryMedia, // цепочки кадров на общих поверхностях
    pub(super) brush: ID2D1SolidColorBrush,
}

impl Gpu {
    pub(super) fn new() -> windows::core::Result<Gpu> {
        // SAFETY: создание устройств через проверенные обёртки COM; все выходные значения — локальные
        // переменные, живые во время вызовов; результат каждого вызова проверяется
        unsafe {
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            let mut dev: Option<ID3D11Device> = None;
            // сначала настоящая видеокарта; если её нет (удалённый сеанс) — программная
            let mut res = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                flags,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            );
            if res.is_err() {
                res = D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    None,
                );
            }
            res?;
            let d3d = dev.ok_or_else(windows::core::Error::empty)?;
            // видео (Media Foundation) пользуется устройством из своих потоков — включаем защиту
            if let Ok(mt) = d3d.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }
            let dxgi: IDXGIDevice = d3d.cast()?;
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_dev = factory.CreateDevice(&dxgi)?;
            let d2d = d2d_dev.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let factory2: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let media: IDXGIFactoryMedia = factory2.cast()?;
            let brush = d2d.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
                None,
            )?;
            Ok(Gpu { d3d, d2d, media, brush })
        }
    }
}

/// Вывод на один монитор: слой окна, цепочка кадров, картинки часов и частицы.
struct Out {
    hwnd: isize,
    rect: (i32, i32, i32, i32),
    w: u32,
    h: u32,
    surface: HANDLE, // наш ключ общей поверхности
    chain: IDXGISwapChain1,
    canvas: ID2D1Bitmap1,
    layers: Vec<(ID2D1Bitmap1, D2D_RECT_F, f32)>,
    parts: Particles,
    paused: bool,
    cleared: bool, // в эффектах «ничего» уже показан прозрачный кадр
}

impl Drop for Out {
    fn drop(&mut self) {
        // главная программа убирает слой; поверхность закрываем у себя
        tell(&drop_line(self.hwnd));
        // SAFETY: surface — наш ключ поверхности, он принадлежит этому выводу и закрывается один раз, здесь
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.surface);
        }
    }
}

#[derive(Default)]
pub(super) struct Renderer {
    pub(super) gpu: Option<Gpu>,
    outs: Vec<Out>,
    video: Option<Video>,
    last_check: Option<std::time::Instant>,
    last_effect: Option<std::time::Instant>,
    pub(super) all_paused: bool,
    pause_reason: String,
    started: Option<std::time::Instant>,
    pub(super) rects: Vec<(isize, (i32, i32, i32, i32))>, // окна мониторов (для проверки, видно ли стол, даже во сне)
    built: Vec<(isize, (i32, i32, i32, i32))>,            // для каких окон уже созданы выводы
    locked_n: u32,                                        // сколько проверок подряд «нет активного окна»
    paused_since: Option<std::time::Instant>,
    pub(super) dormant: bool,       // видеокарта и видео отпущены, пока стол закрыт
    resume: Option<(PathBuf, f64)>, // с какого места продолжить видео после сна
}

impl Renderer {
    /// Начинаем «во сне»: видеокарту берём, только когда рабочий стол действительно виден.
    pub(super) fn asleep() -> Renderer {
        Renderer {
            dormant: true,
            ..Default::default()
        }
    }

    pub(super) fn reset(&mut self) {
        if let Some(v) = self.video.take() {
            v.shutdown();
        }
        self.drop_gpu();
    }

    /// Отпустить слои окон и видеокарту.
    fn drop_gpu(&mut self) {
        self.outs.clear();
        self.gpu = None;
    }

    /// Рабочего стола давно не видно — отпускаем видео и видеокарту, чтобы не держать память.
    fn sleep(&mut self) {
        if let Some(v) = self.video.take() {
            // SAFETY: обычный вызов COM у живого проигрывателя
            let pos = unsafe { v.engine.GetCurrentTime() };
            self.resume = Some((v.path.clone(), if pos.is_finite() { pos } else { 0.0 }));
            v.shutdown();
        }
        self.started = None; // время анимации — заново после сна
        self.drop_gpu();
        self.dormant = true;
        crate::util::trim_memory();
        log("живые обои: стол давно закрыт — отпускаю видеокарту до его появления");
    }

    /// Новые настройки или окна: пересоздать выводы и видео, где нужно.
    pub(super) fn apply(&mut self, s: &Settings, faces: &[Face]) -> windows::core::Result<()> {
        let g = self.gpu.as_ref().ok_or_else(windows::core::Error::empty)?;
        let video = matches!(s.mode, Mode::Video(_));
        // выводы: те же окна и размеры оставляем, остальные пересоздаём (по списку окон, а не по
        // удачно созданным выводам — иначе один неудачный монитор пересоздавал бы всё на каждом сообщении)
        let want: Vec<(isize, (i32, i32, i32, i32))> = faces.iter().map(|f| (f.hwnd, f.rect)).collect();
        if want != self.built || self.outs.is_empty() {
            self.outs.clear();
            for f in faces {
                match make_out(g, f) {
                    Ok(o) => self.outs.push(o),
                    Err(e) => log(&format!("живые обои: не удалось подготовить слой для монитора: {e}")),
                }
            }
            self.built = want;
        }
        // часы и погода поверх видео (вывод ↔ монитор — по окну)
        for o in self.outs.iter_mut() {
            let Some(f) = faces.iter().find(|f| f.hwnd == o.hwnd) else {
                continue;
            };
            o.layers.clear();
            o.cleared = false;
            if video {
                for l in &f.layers {
                    let (w, h) = ((l.rect.2 - l.rect.0).max(0) as u32, (l.rect.3 - l.rect.1).max(0) as u32);
                    if w == 0 || h == 0 || w > 16384 || h > 16384 || l.px.len() < w as usize * h as usize {
                        continue;
                    }
                    let props = bitmap_props(D2D1_BITMAP_OPTIONS_NONE);
                    // SAFETY: l.px — живой срез не короче w·h точек (проверено выше), шаг строки — w·4 байт;
                    // Direct2D копирует точки к себе во время вызова
                    let bmp = unsafe {
                        g.d2d
                            .CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(l.px.as_ptr() as *const _), w * 4, &props)?
                    };
                    let dst = D2D_RECT_F {
                        left: l.rect.0 as f32,
                        top: l.rect.1 as f32,
                        right: l.rect.2 as f32,
                        bottom: l.rect.3 as f32,
                    };
                    o.layers.push((bmp, dst, l.opacity));
                }
            }
            let effect = match s.mode {
                Mode::Effects(e) => e,
                _ => Effect::None,
            };
            o.parts.setup(effect, s.density, o.w as f32, o.h as f32);
        }
        // видео: открыть новое, закрыть ненужное
        match &s.mode {
            Mode::Video(p) => {
                if self.video.as_ref().map(|v| &v.path != p).unwrap_or(true) {
                    if let Some(v) = self.video.take() {
                        v.shutdown();
                    }
                    match Video::open(g, p) {
                        Ok(v) => {
                            if let Some((rp, pos)) = self.resume.take() {
                                if &rp == p {
                                    v.seek.set(Some(pos));
                                }
                            }
                            v.set_playing(!self.all_paused);
                            self.video = Some(v);
                        }
                        Err(e) => log(&format!("живые обои: видео не открылось ({e}): {}", p.display())),
                    }
                }
            }
            _ => {
                if let Some(v) = self.video.take() {
                    v.shutdown();
                }
            }
        }
        self.last_check = None;
        Ok(())
    }

    /// Один шаг: проверить, видно ли рабочий стол, и нарисовать кадр там, где нужно.
    /// Ok(false) — всё на паузе.
    pub(super) fn frame(&mut self, s: &Settings) -> windows::core::Result<bool> {
        let now = std::time::Instant::now();
        let started = *self.started.get_or_insert(now);
        // раз в полсекунды: какие мониторы закрыты окнами, не заблокирован ли экран, нет ли батареи
        if self
            .last_check
            .map(|t| now - t >= std::time::Duration::from_millis(500))
            .unwrap_or(true)
        {
            self.last_check = Some(now);
            self.check_desktop(s, now);
        }
        if self.dormant {
            return Ok(false);
        }
        if self.all_paused {
            if self
                .paused_since
                .map(|t| now - t >= std::time::Duration::from_secs(15))
                .unwrap_or(false)
            {
                self.sleep();
            }
            return Ok(false);
        }
        if self.outs.is_empty() {
            return Ok(false);
        }
        // время для покачиваний и мерцания: по модулю часа, чтобы через дни работы не терялась точность
        let t = ((now - started).as_secs_f64() % 3600.0) as f32;
        match &s.mode {
            Mode::Video(_) => self.draw_video(s),
            Mode::Effects(_) => self.draw_effects(now, t),
            Mode::Off => Ok(false),
        }
    }

    /// Проверка «видно ли рабочий стол»: какие мониторы закрыты окнами, не заблокирован ли экран,
    /// не от батареи ли работаем. Ставит паузу выводам и видео, пишет причину в журнал.
    fn check_desktop(&mut self, s: &Settings, now: std::time::Instant) {
        // нет активного окна — это блокировка экрана, но мимолётно так бывает и при переключении окон
        self.locked_n = if screen_locked() { self.locked_n + 1 } else { 0 };
        let (locked, battery) = (self.locked_n >= 2, s.pause_battery && on_battery());
        let covered = covered_monitors(&self.rects);
        let why = covered
            .iter()
            .flatten()
            .next()
            .map(|c| format!("рабочий стол закрыт окном «{c}»"))
            .unwrap_or_default();
        let paused: Vec<bool> = covered.iter().map(|c| locked || battery || c.is_some()).collect();
        for o in self.outs.iter_mut() {
            // по окну монитора находим его состояние
            let i = self.rects.iter().position(|r| r.0 == o.hwnd);
            o.paused = i.map(|i| paused[i]).unwrap_or(true);
        }
        let all = paused.iter().all(|&p| p);
        // в журнал — почему замерли (помогает, если эффекты «не видны»); пишем только при перемене
        let reason = if !all {
            String::new()
        } else if locked {
            "экран заблокирован".to_string()
        } else if battery {
            "работа от батареи".to_string()
        } else {
            why
        };
        // пока от главной программы не пришли окна мониторов — писать нечего
        if reason != self.pause_reason && !self.rects.is_empty() {
            log(&if all {
                format!("живые обои: пауза — {reason}")
            } else {
                "живые обои: рисую".to_string()
            });
            self.pause_reason = reason;
        }
        if all != self.all_paused {
            self.all_paused = all;
            self.paused_since = if all { Some(now) } else { None };
            if let Some(v) = &self.video {
                v.set_playing(!all);
            }
        }
    }

    /// Кадр видео на все мониторы без паузы (и часы с погодой поверх). Ok(false) — показывать нечего.
    fn draw_video(&mut self, s: &Settings) -> windows::core::Result<bool> {
        let Some(g) = &self.gpu else { return Ok(false) };
        let Some(v) = &self.video else { return Ok(false) };
        if v.failed() {
            return Ok(false);
        }
        // новый кадр видео есть? (иначе ничего не рисуем — экономим)
        if !v.new_frame() {
            return Ok(true);
        }
        let (vw, vh) = v.size();
        if vw == 0 || vh == 0 {
            return Ok(true);
        }
        // общая область: монитор или все мониторы вместе (единые обои)
        let union = if s.span {
            self.outs.iter().fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |a, o| {
                (a.0.min(o.rect.0), a.1.min(o.rect.1), a.2.max(o.rect.2), a.3.max(o.rect.3))
            })
        } else {
            (0, 0, 0, 0)
        };
        for o in self.outs.iter_mut().filter(|o| !o.paused) {
            let area = if s.span { union } else { o.rect };
            let src = fill_crop(vw, vh, area, o.rect);
            // SAFETY: вызовы COM у живых объектов (цепочка кадров, проигрыватель, Direct2D);
            // src, dst и black — локальные значения, живые во время вызова; BeginDraw и EndDraw идут парой
            unsafe {
                let tex: ID3D11Texture2D = o.chain.GetBuffer(0)?;
                let dst = RECT {
                    left: 0,
                    top: 0,
                    right: o.w as i32,
                    bottom: o.h as i32,
                };
                let black = MFARGB {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbAlpha: 255,
                };
                v.engine.TransferVideoFrame(&tex, Some(&src), &dst, Some(&black))?;
                if !o.layers.is_empty() {
                    g.d2d.SetTarget(&o.canvas);
                    g.d2d.BeginDraw();
                    for (bmp, dst, op) in &o.layers {
                        g.d2d
                            .DrawBitmap(bmp, Some(dst), *op, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
                    }
                    g.d2d.EndDraw(None, None)?;
                }
                o.chain.Present(0, DXGI_PRESENT(0)).ok()?;
            }
        }
        Ok(true)
    }

    /// Кадр эффекта (частицы) на все мониторы без паузы; `t` — время для покачиваний и мерцания.
    fn draw_effects(&mut self, now: std::time::Instant, t: f32) -> windows::core::Result<bool> {
        let Some(g) = &self.gpu else { return Ok(false) };
        // эффекты — 30 кадров в секунду: глазу хватает, а работы вдвое меньше
        let due = self
            .last_effect
            .map(|l| now - l >= std::time::Duration::from_millis(31))
            .unwrap_or(true);
        if !due {
            return Ok(true);
        }
        let dt = self.last_effect.map(|l| (now - l).as_secs_f32()).unwrap_or(0.0).min(0.1);
        self.last_effect = Some(now);
        for o in self.outs.iter_mut().filter(|o| !o.paused) {
            let empty = o.parts.is_empty();
            if empty && o.cleared {
                continue; // показывать нечего, прозрачный кадр уже стоит
            }
            o.parts.step(dt, t);
            // SAFETY: вызовы COM у живых объектов; BeginDraw и EndDraw идут парой
            unsafe {
                g.d2d.SetTarget(&o.canvas);
                g.d2d.BeginDraw();
                g.d2d.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
                o.parts.draw(&g.d2d, &g.brush, t);
                g.d2d.SetTransform(&Matrix3x2::identity());
                g.d2d.EndDraw(None, None)?;
                o.chain.Present(0, DXGI_PRESENT(0)).ok()?;
            }
            o.cleared = empty;
        }
        Ok(true)
    }
}

fn bitmap_props(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: options,
        colorContext: std::mem::ManuallyDrop::new(None),
    }
}

/// Ключ поверхности, который закроется сам, если вывод так и не создан (ошибка на полпути).
struct SurfaceGuard(Option<HANDLE>);

impl SurfaceGuard {
    fn take(mut self) -> HANDLE {
        self.0.take().unwrap_or_default()
    }
}

impl Drop for SurfaceGuard {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            // SAFETY: ключ создан в make_out и никому не отдан (иначе его забрали бы через take) — закрываем один раз
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

/// Вывод на монитор: общая поверхность + цепочка кадров размером с монитор. Ключ поверхности
/// передаём главной программе — она покажет её слоем поверх окна часов.
fn make_out(g: &Gpu, f: &Face) -> windows::core::Result<Out> {
    let (w, h) = ((f.rect.2 - f.rect.0).max(1) as u32, (f.rect.3 - f.rect.1).max(1) as u32);
    // SAFETY: вызовы через проверенные обёртки COM, результаты проверяются; desc и theirs — локальные
    // переменные. Ключ поверхности держит guard (закроет при ошибке на полпути). PARENT — ключ процесса
    // главной программы с правом дублирования, открытый в child_main; DuplicateHandle кладёт копию ключа
    // поверхности в главную программу и ей же сообщается номер копии.
    unsafe {
        // 3 = чтение и запись (COMPOSITIONOBJECT_ALL_ACCESS)
        let guard = SurfaceGuard(Some(DCompositionCreateSurfaceHandle(3, None)?));
        let surface = guard.0.unwrap_or_default();
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let chain = g
            .media
            .CreateSwapChainForCompositionSurfaceHandle(&g.d3d, Some(surface), &desc, None)?;
        let buf: IDXGISurface = chain.GetBuffer(0)?;
        let props = bitmap_props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW);
        let canvas = g.d2d.CreateBitmapFromDxgiSurface(&buf, Some(&props))?;
        // первый кадр — прозрачный, чтобы до первого рисования не мелькнул чёрный
        g.d2d.SetTarget(&canvas);
        g.d2d.BeginDraw();
        g.d2d.Clear(Some(&D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        }));
        g.d2d.EndDraw(None, None)?;
        chain.Present(0, DXGI_PRESENT(0)).ok()?;
        // ключ — в процесс главной программы и номер ключа ей
        let parent = *PARENT.get().ok_or_else(windows::core::Error::empty)?;
        let mut theirs = HANDLE::default();
        let me = windows::Win32::System::Threading::GetCurrentProcess();
        windows::Win32::Foundation::DuplicateHandle(
            me,
            surface,
            HANDLE(parent as *mut _),
            &mut theirs,
            0,
            false,
            windows::Win32::Foundation::DUPLICATE_SAME_ACCESS,
        )?;
        tell(&surf_line(f.hwnd, theirs.0 as isize));
        Ok(Out {
            hwnd: f.hwnd,
            rect: f.rect,
            w,
            h,
            surface: guard.take(),
            chain,
            canvas,
            layers: Vec::new(),
            parts: Particles::default(),
            paused: false,
            cleared: false,
        })
    }
}

/// Какую часть кадра видео взять, чтобы заполнить область (как «заполнение» у обоев),
/// и какой кусок этой области приходится на монитор `part`.
pub(super) fn fill_crop(vw: u32, vh: u32, area: (i32, i32, i32, i32), part: (i32, i32, i32, i32)) -> MFVideoNormalizedRect {
    let (aw, ah) = ((area.2 - area.0).max(1) as f32, (area.3 - area.1).max(1) as f32);
    let (va, fa) = (vw as f32 / vh as f32, aw / ah);
    // видимая доля кадра по ширине и высоте
    let (fw, fh) = if va > fa { (fa / va, 1.0) } else { (1.0, va / fa) };
    let (x0, y0) = ((1.0 - fw) / 2.0, (1.0 - fh) / 2.0);
    let nx = |x: i32| x0 + fw * ((x - area.0) as f32 / aw);
    let ny = |y: i32| y0 + fh * ((y - area.1) as f32 / ah);
    MFVideoNormalizedRect {
        left: nx(part.0),
        top: ny(part.1),
        right: nx(part.2),
        bottom: ny(part.3),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn rect(r: &MFVideoNormalizedRect) -> (f32, f32, f32, f32) {
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn crop() {
        // видео 16:9 на экране 16:10 — обрезаются края по ширине
        let r = fill_crop(1920, 1080, (0, 0, 1920, 1200), (0, 0, 1920, 1200));
        assert!((r.top - 0.0).abs() < 1e-4 && (r.bottom - 1.0).abs() < 1e-4);
        // видно 1.6/1.778 = 90% ширины — по 5% с каждого края
        assert!((r.left - 0.05).abs() < 1e-3 && (r.right - 0.95).abs() < 1e-3);
        // два монитора рядом, видео на оба: левый получает левую половину кадра
        let l = fill_crop(3840, 1080, (0, 0, 3840, 1080), (0, 0, 1920, 1080));
        assert!((l.left - 0.0).abs() < 1e-4 && (l.right - 0.5).abs() < 1e-4);
    }

    // видео тех же пропорций, что экран, показывается целиком — при любом размере кадра
    #[test]
    fn same_shape_is_not_cropped() {
        for (vw, vh) in [(1920, 1080), (3840, 2160), (640, 360)] {
            let r = fill_crop(vw, vh, (0, 0, 1920, 1080), (0, 0, 1920, 1080));
            let (l, t, rr, b) = rect(&r);
            assert!(
                near(l, 0.0) && near(t, 0.0) && near(rr, 1.0) && near(b, 1.0),
                "{vw}×{vh}: {:?}",
                rect(&r)
            );
        }
    }

    // видео уже экрана (4:3 на 16:9) — обрезаются верх и низ
    #[test]
    fn narrow_video_loses_top_and_bottom() {
        let r = fill_crop(1440, 1080, (0, 0, 1920, 1080), (0, 0, 1920, 1080));
        assert!(near(r.left, 0.0) && near(r.right, 1.0));
        // видно (4/3)/(16/9) = 75% высоты — по 12,5% сверху и снизу
        assert!(near(r.top, 0.125) && near(r.bottom, 0.875), "{:?}", rect(&r));
    }

    // одно видео на два монитора: куски стыкуются без щели и вместе дают то же, что один большой экран
    #[test]
    fn spanned_parts_join() {
        let area = (-1920, 0, 1920, 1080);
        let (l, r) = (
            fill_crop(1920, 1080, area, (-1920, 0, 0, 1080)),
            fill_crop(1920, 1080, area, (0, 0, 1920, 1080)),
        );
        let whole = fill_crop(1920, 1080, area, area);
        assert!(near(l.right, r.left) && near(l.right, 0.5));
        assert!(near(l.left, whole.left) && near(r.right, whole.right));
        assert!(near(l.top, whole.top) && near(l.bottom, r.bottom));
        // экран 32:9, видео 16:9 — по высоте видна половина кадра
        assert!(near(whole.top, 0.25) && near(whole.bottom, 0.75), "{:?}", rect(&whole));
    }

    // мониторы один над другим и монитор со сдвигом внутри общей области
    #[test]
    fn stacked_and_offset_parts() {
        let area = (0, 0, 1920, 2160);
        let (top, bottom) = (
            fill_crop(1080, 1920, area, (0, 0, 1920, 1080)),
            fill_crop(1080, 1920, area, (0, 1080, 1920, 2160)),
        );
        assert!(near(top.bottom, bottom.top) && near(top.bottom, 0.5));
        // часть всегда лежит внутри кадра
        for r in [top, bottom, fill_crop(1920, 1080, (0, 0, 3000, 1500), (1000, 300, 3000, 1500))] {
            let (l, t, rr, b) = rect(&r);
            assert!(
                l >= -1e-4 && t >= -1e-4 && rr <= 1.0001 && b <= 1.0001 && l < rr && t < b,
                "{:?}",
                rect(&r)
            );
        }
    }

    // вырожденные размеры (область нулевой ширины) не дают деления на ноль
    #[test]
    fn empty_area_is_safe() {
        let r = fill_crop(1920, 1080, (0, 0, 0, 0), (0, 0, 0, 0));
        assert!(rect(&r).0.is_finite() && rect(&r).1.is_finite() && rect(&r).2.is_finite() && rect(&r).3.is_finite());
    }

    // «спящий» вывод: видеокарту не берём, пока рабочий стол не виден
    #[test]
    fn renderer_starts_asleep() {
        let r = Renderer::asleep();
        assert!(r.dormant && r.gpu.is_none() && r.outs.is_empty() && r.rects.is_empty() && !r.all_paused);
    }
}
