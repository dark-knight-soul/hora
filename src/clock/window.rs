// Clock — окна часов на мониторах: создание, встраивание в рабочий стол, порядок по высоте,
// запуск анимации смены обоев. Сама перерисовка часов — в render.
use super::anim::{anim_windows, finish_anim, now_ms, Anim, AnimState, ANIMS, ANIM_TIMER};
use super::desktop::{find_host, right_below, Host};
use super::fonts::FontStore;
use super::paint::{face_proc, PaintData, PAINT};
use super::plate::BlurCache;
use crate::util::{log, wide};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Окно часов на одном мониторе.
pub(super) struct Face {
    pub(super) hwnd: HWND,
    pub(super) mon: usize,
    pub(super) rect: RECT,
    pub(super) visible: bool,
}

pub struct Clock {
    pub(super) faces: Vec<Face>,
    pub(super) parent: HWND,
    pub(super) host: Host,
    pub(super) fonts: FontStore,
    pub(super) hinst: HINSTANCE,
    pub(super) cache: std::path::PathBuf,
    /// true — окна непрозрачные на весь монитор и сами рисуют обои (схема для рабочего стола Windows);
    /// false — прозрачные окна только под часы (запасной вариант, если встроиться не удалось)
    pub(super) opaque: bool,
    pub(super) bg_ready: bool,
    /// размытые обои под подложками: (монитор, погода ли) → кэш
    pub(super) blur_cache: Vec<((usize, bool), BlurCache)>,
    /// окна нужны на всех мониторах (живые обои), даже где нет часов и погоды
    pub all_monitors: bool,
}

impl Clock {
    pub fn new(hinst: HINSTANCE, cache: std::path::PathBuf) -> Self {
        // SAFETY: структура wc заполнена целиком; имя класса cls живёт до конца вызова (система его копирует);
        // face_proc — оконная процедура с нужной сигнатурой, она существует всё время работы программы
        unsafe {
            let cls = wide("WallClockFace");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(face_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: cls.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
        }
        Clock {
            faces: Vec::new(),
            parent: std::ptr::null_mut(),
            host: Host::None,
            fonts: FontStore::default(),
            hinst,
            cache,
            opaque: false,
            bg_ready: false,
            blur_cache: Vec::new(),
            all_monitors: false,
        }
    }

    /// Окна живы, встроены в рабочий стол и стоят ровно на нужных мониторах?
    fn alive(&self, want: &[(usize, RECT)]) -> bool {
        // SAFETY: IsWindow и GetParent принимают любое значение окна и сами его проверяют; указателей нет
        unsafe {
            if self.faces.len() != want.len() {
                return false;
            }
            if !self.parent.is_null() && IsWindow(self.parent) == 0 {
                return false;
            }
            self.faces.iter().zip(want).all(|(f, (m, r))| {
                f.mon == *m
                    && crate::util::same_rect(&f.rect, r)
                    && IsWindow(f.hwnd) != 0
                    && (self.parent.is_null() || GetParent(f.hwnd) == self.parent)
            })
        }
    }

    /// Создаёт окно и встраивает его в рабочий стол (сразу под иконки).
    pub(super) fn new_child(&self) -> Option<HWND> {
        // SAFETY: имя класса и заголовок — строки UTF-16 с нулём, живут до конца вызова CreateWindowExW.
        // Дальше работаем со своим только что созданным окном; progman, workerw и defview — окна Explorer,
        // найденные find_host: если их уже нет, вызовы просто вернут ошибку.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                wide("WallClockFace").as_ptr(),
                wide("Hora").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                self.hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                log("не удалось создать окно часов");
                return None;
            }
            match self.host {
                Host::Raised { progman, defview } => {
                    // непрозрачное «слоёное» окно: так его рисует новый рабочий стол Windows 11
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                    SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS) as isize);
                    SetParent(hwnd, progman);
                    let after = if defview.is_null() { HWND_TOP } else { defview };
                    SetWindowPos(hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                Host::Classic { workerw } => {
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                    SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS) as isize);
                    SetParent(hwnd, workerw);
                }
                Host::None => {
                    SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
            Some(hwnd)
        }
    }

    fn create_face(&mut self, mon: usize, rect: RECT) -> Option<Face> {
        let hwnd = self.new_child()?;
        PAINT.with(|p| {
            p.borrow_mut().push(PaintData {
                hwnd,
                bg_file: crate::bg::file_for(&self.cache, mon),
                clock: Vec::new(),
                rect: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                wx: Vec::new(),
                wrect: RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                opacity: 100,
            })
        });
        Some(Face {
            hwnd,
            mon,
            rect,
            visible: false,
        })
    }

    /// Создаёт окна часов на нужных мониторах (или пересоздаёт, если Explorer перезапускался / мониторы поменялись).
    pub(super) fn ensure(&mut self, want: &[(usize, RECT)]) {
        if self.alive(want) {
            return;
        }
        self.destroy();
        self.host = find_host();
        let (parent, opaque) = match self.host {
            Host::Raised { progman, .. } => (progman, true),
            Host::Classic { workerw } => (workerw, true),
            Host::None => (std::ptr::null_mut(), false),
        };
        self.parent = parent;
        self.opaque = opaque;
        for (m, r) in want {
            if let Some(f) = self.create_face(*m, *r) {
                self.faces.push(f);
            }
        }
        log(&format!("часы встроены: {:?}, мониторов с часами: {}", self.host, self.faces.len()));
    }

    pub fn destroy(&mut self) {
        // SAFETY: удаляем только свои окна, из потока, который их создал; закрытые окна пропускает IsWindow
        unsafe {
            for h in anim_windows() {
                finish_anim(h);
            }
            for f in &self.faces {
                if IsWindow(f.hwnd) != 0 {
                    DestroyWindow(f.hwnd);
                }
            }
        }
        self.faces.clear();
        PAINT.with(|p| p.borrow_mut().clear());
        self.parent = std::ptr::null_mut();
    }

    pub fn hide(&mut self) {
        for f in &mut self.faces {
            // SAFETY: наше окно; для закрытого окна вызов просто ничего не сделает
            unsafe { ShowWindow(f.hwnd, SW_HIDE) };
            f.visible = false;
        }
    }

    /// Окно рабочего стола (Progman), внутри которого живут часы, — чтобы следить за перестановками в нём.
    pub fn host_window(&self) -> HWND {
        match self.host {
            Host::Raised { progman, .. } => progman,
            Host::Classic { workerw } => workerw,
            Host::None => std::ptr::null_mut(),
        }
    }

    /// Explorer при смене обоев кладёт свой слой обоев поверх часов. Возвращаем часы сразу под иконки.
    /// Возвращает true, если пришлось что-то переставить.
    pub fn fix_z(&mut self) -> bool {
        let Host::Raised { defview, .. } = self.host else { return false };
        if defview.is_null() {
            return false;
        }
        let mut ours: Vec<HWND> = self.faces.iter().map(|f| f.hwnd).collect();
        ours.extend(anim_windows());
        let mut moved = false;
        // SAFETY: только перестановка окон по высоте; значения окон проверяет система, указателей нет
        unsafe {
            // окна-накладки анимации должны быть выше окон часов, поэтому их ставим последними (сразу под иконки)
            for &h in ours.iter() {
                if IsWindow(h) != 0 && !right_below(defview, h, &ours) {
                    SetWindowPos(h, defview, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    moved = true;
                }
            }
            if moved {
                for &h in anim_windows().iter() {
                    SetWindowPos(h, defview, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
        moved
    }

    /// Фон (подготовленные обои) обновился у мониторов из маски — перерисовать окна,
    /// при желании с анимацией перехода со старых обоев.
    pub fn bg_updated(&mut self, mask: usize, anim: Option<(Anim, u32)>) {
        self.bg_ready = true;
        if !self.opaque {
            return;
        }
        for i in 0..self.faces.len() {
            let f = &self.faces[i];
            if mask & (1 << f.mon.min(31)) == 0 || !f.visible {
                continue;
            }
            if let Some((kind, ms)) = anim {
                self.start_anim(i, kind, ms);
            }
            let f = &self.faces[i];
            // SAFETY: наше окно; пустой указатель на прямоугольник значит «всё окно»
            unsafe {
                InvalidateRect(f.hwnd, std::ptr::null(), 0);
                UpdateWindow(f.hwnd);
            }
        }
    }

    /// Кладёт поверх окна часов накладку со старыми обоями и запускает её исчезновение.
    fn start_anim(&mut self, i: usize, kind: Anim, ms: u32) {
        let face = self.faces[i].hwnd;
        let prev = crate::bg::prev_for(&self.cache, self.faces[i].mon);
        if !prev.is_file() {
            return;
        }
        let Some(ov) = self.new_child() else { return };
        // SAFETY: wr и org — локальные структуры, живые во время вызовов; face и ov — наши окна,
        // parent — окно Explorer (для закрытого окна вызовы вернут ошибку); таймер без своей процедуры
        unsafe {
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(face, &mut wr);
            let mut org = POINT { x: wr.left, y: wr.top };
            if !self.parent.is_null() {
                ScreenToClient(self.parent, &mut org);
            }
            let (w, h) = (wr.right - wr.left, wr.bottom - wr.top);
            // накладка: прошлый фон + те же часы, что сейчас на экране
            let z = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let (clock, rect, wx, wrect, opacity) = PAINT.with(|p| {
                p.borrow()
                    .iter()
                    .find(|d| d.hwnd == face)
                    .map(|d| (d.clock.clone(), d.rect, d.wx.clone(), d.wrect, d.opacity))
                    .unwrap_or((Vec::new(), z, Vec::new(), z, 100))
            });
            PAINT.with(|p| {
                p.borrow_mut().push(PaintData {
                    hwnd: ov,
                    bg_file: prev,
                    clock,
                    rect,
                    wx,
                    wrect,
                    opacity,
                })
            });
            // сразу под иконками — то есть над окном часов
            let after = match self.host {
                Host::Raised { defview, .. } if !defview.is_null() => defview,
                _ => HWND_TOP,
            };
            SetWindowPos(ov, after, org.x, org.y, w, h, SWP_NOACTIVATE);
            ShowWindow(ov, SW_SHOWNOACTIVATE);
            UpdateWindow(ov);
            ANIMS.with(|a| {
                a.borrow_mut().push(AnimState {
                    hwnd: ov,
                    kind,
                    start: now_ms(),
                    dur: ms as u64,
                    x: org.x,
                    y: org.y,
                    w,
                    h,
                })
            });
            SetTimer(ov, ANIM_TIMER, 15, None);
        }
    }

    /// Окна часов для живых обоев: окно, монитор и (для видео) картинки часов и погоды,
    /// которые надо положить поверх кадров.
    pub fn live_faces(&self, with_layers: bool) -> Vec<crate::live::Face> {
        if !self.opaque || !self.bg_ready {
            return Vec::new();
        }
        self.faces
            .iter()
            .filter(|f| f.visible)
            .map(|f| {
                let layers = if with_layers {
                    PAINT.with(|p| {
                        p.borrow()
                            .iter()
                            .find(|d| d.hwnd == f.hwnd)
                            .map(|d| {
                                let op = d.opacity.clamp(10, 100) as f32 / 100.0;
                                [(&d.clock, d.rect), (&d.wx, d.wrect)]
                                    .into_iter()
                                    .filter(|(px, r)| !px.is_empty() && r.right > r.left)
                                    .map(|(px, r)| crate::live::Layer {
                                        px: std::sync::Arc::new(px.clone()),
                                        rect: (r.left, r.top, r.right, r.bottom),
                                        opacity: op,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default()
                    })
                } else {
                    Vec::new()
                };
                crate::live::Face {
                    hwnd: f.hwnd as isize,
                    rect: (f.rect.left, f.rect.top, f.rect.right, f.rect.bottom),
                    layers,
                }
            })
            .collect()
    }
}
