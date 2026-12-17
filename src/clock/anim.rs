// Анимация смены обоев.
// Поверх окна часов ненадолго кладётся окно-накладка со СТАРЫМИ обоями, а само окно часов сразу
// рисует новые. Накладка исчезает одним из эффектов. Эффекты делает система (прозрачность, положение,
// форма окна), поэтому процессор почти не нагружается и лишней памяти не нужно.
use super::paint::PAINT;
use crate::config::WallAnim;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Номер таймера кадров анимации (у окна-накладки).
pub(super) const ANIM_TIMER: usize = 77;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Anim {
    Fade,
    Slide,
    Wipe,
    Circle,
    Blinds,
}

impl Anim {
    /// Эффект по настройке (None — без анимации).
    pub fn from_cfg(choice: WallAnim) -> Option<Anim> {
        match choice {
            WallAnim::Fade => Some(Anim::Fade),
            WallAnim::Slide => Some(Anim::Slide),
            WallAnim::Wipe => Some(Anim::Wipe),
            WallAnim::Circle => Some(Anim::Circle),
            WallAnim::Blinds => Some(Anim::Blinds),
            WallAnim::Random => {
                let all = [Anim::Fade, Anim::Slide, Anim::Wipe, Anim::Circle, Anim::Blinds];
                Some(all[crate::util::Rng::new().below(all.len())])
            }
            WallAnim::None => None,
        }
    }
}

/// Идущая анимация: окно-накладка, эффект, начало и длительность (мс), место и размер накладки.
#[derive(Clone, Copy)]
pub(super) struct AnimState {
    pub(super) hwnd: HWND,
    pub(super) kind: Anim,
    pub(super) start: u64,
    pub(super) dur: u64,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: i32,
    pub(super) h: i32,
}

thread_local! {
    pub(super) static ANIMS: std::cell::RefCell<Vec<AnimState>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn now_ms() -> u64 {
    // SAFETY: функция без параметров, просто возвращает число
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// Плавный разгон и торможение.
fn ease(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Один кадр анимации накладки; в конце накладка удаляется.
// SAFETY: вызывать из потока окон (из оконной процедуры по таймеру) с окном-накладкой. Указателей не
// разыменовывает; области (HRGN), отданные в SetWindowRgn, дальше принадлежат системе — их не удаляем,
// а вспомогательные удаляем сами.
pub(super) unsafe fn anim_tick(hwnd: HWND) {
    let Some(s) = ANIMS.with(|a| a.borrow().iter().find(|s| s.hwnd == hwnd).copied()) else {
        KillTimer(hwnd, ANIM_TIMER);
        return;
    };
    let t = ((now_ms().saturating_sub(s.start)) as f32 / s.dur.max(1) as f32).clamp(0.0, 1.0);
    let e = ease(t);
    if t >= 1.0 {
        finish_anim(hwnd);
        return;
    }
    match s.kind {
        Anim::Fade => {
            SetLayeredWindowAttributes(hwnd, 0, (255.0 * (1.0 - e)) as u8, LWA_ALPHA);
        }
        Anim::Slide => {
            // старые обои уезжают влево и бледнеют
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                s.x - (s.w as f32 * e) as i32,
                s.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            SetLayeredWindowAttributes(hwnd, 0, (255.0 * (1.0 - 0.6 * e)) as u8, LWA_ALPHA);
        }
        Anim::Wipe => {
            // шторка открывает новые обои слева направо
            let rgn = CreateRectRgn((s.w as f32 * e) as i32, 0, s.w, s.h);
            SetWindowRgn(hwnd, rgn, 1);
        }
        Anim::Circle => {
            // новые обои проступают кругом из центра
            let full = CreateRectRgn(0, 0, s.w, s.h);
            let r = ((s.w as f32).hypot(s.h as f32) / 2.0 * e) as i32;
            let (cx, cy) = (s.w / 2, s.h / 2);
            let ell = CreateEllipticRgn(cx - r, cy - r, cx + r, cy + r);
            CombineRgn(full, full, ell, RGN_DIFF);
            DeleteObject(ell as _);
            SetWindowRgn(hwnd, full, 1);
        }
        Anim::Blinds => {
            // жалюзи: полосы старых обоев сужаются
            let n = 10;
            let sh = (s.h + n - 1) / n;
            let vis = (sh as f32 * (1.0 - e)) as i32;
            let rgn = CreateRectRgn(0, 0, 0, 0);
            for i in 0..n {
                let strip = CreateRectRgn(0, i * sh, s.w, i * sh + vis);
                CombineRgn(rgn, rgn, strip, RGN_OR);
                DeleteObject(strip as _);
            }
            SetWindowRgn(hwnd, rgn, 1);
        }
    }
}

/// Заканчивает анимацию: останавливает таймер, забывает накладку и удаляет её окно.
// SAFETY: вызывать из потока окон. Указателей не разыменовывает; закрытое окно функции Win32 просто не примут.
pub(super) unsafe fn finish_anim(hwnd: HWND) {
    KillTimer(hwnd, ANIM_TIMER);
    ANIMS.with(|a| a.borrow_mut().retain(|s| s.hwnd != hwnd));
    PAINT.with(|p| p.borrow_mut().retain(|d| d.hwnd != hwnd));
    if IsWindow(hwnd) != 0 {
        DestroyWindow(hwnd);
    }
}

/// Окна-накладки, которые сейчас анимируются.
pub(super) fn anim_windows() -> Vec<HWND> {
    ANIMS.with(|a| a.borrow().iter().map(|s| s.hwnd).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_from_setting() {
        assert_eq!(Anim::from_cfg(WallAnim::Fade), Some(Anim::Fade));
        assert_eq!(Anim::from_cfg(WallAnim::Slide), Some(Anim::Slide));
        assert_eq!(Anim::from_cfg(WallAnim::Wipe), Some(Anim::Wipe));
        assert_eq!(Anim::from_cfg(WallAnim::Circle), Some(Anim::Circle));
        assert_eq!(Anim::from_cfg(WallAnim::Blinds), Some(Anim::Blinds));
        // «без анимации» и непонятное слово в файле настроек — анимации нет
        assert_eq!(Anim::from_cfg(WallAnim::None), None);
        assert_eq!(Anim::from_cfg(WallAnim::default()), None);
    }

    #[test]
    fn random_effect_is_always_some() {
        for _ in 0..50 {
            assert!(Anim::from_cfg(WallAnim::Random).is_some());
        }
    }

    // плавный ход: начинается в 0, кончается в 1, середина ровно посередине, назад не идёт
    #[test]
    fn ease_curve() {
        assert_eq!((ease(0.0), ease(0.5), ease(1.0)), (0.0, 0.5, 1.0));
        assert_eq!(ease(0.25), 0.0625);
        assert_eq!(ease(0.75), 0.9375);
        let mut prev = 0.0;
        for i in 0..=100 {
            let (t, v) = (i as f32 / 100.0, ease(i as f32 / 100.0));
            assert!(v >= prev && (0.0..=1.0).contains(&v), "t = {t}");
            // разгон и торможение зеркальны
            assert!((v + ease(1.0 - t) - 1.0).abs() < 1e-5, "t = {t}");
            prev = v;
        }
    }

    #[test]
    fn clock_goes_forward() {
        let a = now_ms();
        assert!(now_ms() >= a);
        // в этом потоке анимаций нет — и окон-накладок тоже
        assert!(anim_windows().is_empty());
    }
}
