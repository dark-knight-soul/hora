// Специальные возможности Windows, которые учитывает окно настроек:
//   высокая контрастность («Контрастные темы») — окно берёт системные цвета вместо своих;
//   «Размер текста» (100–225 %) — шрифты и всё, что от них зависит, становятся крупнее;
//   «Показывать анимацию в Windows» — выключена: переходы происходят сразу;
//   светлый или тёмный режим приложений — для темы окна «как в Windows».
// Чтение настроек — маленькие функции read_*, по одной на настройку; всё остальное здесь — чистые
// функции, их проверяют тесты с подставными значениями (сами настройки Windows тесты не меняют).
use crate::util::wide;
use std::cell::Cell;
use std::ffi::c_void;
use std::time::{Duration, Instant};

/// Системные цвета, из которых складывается тема высокой контрастности (как их отдаёт
/// GetSysColor: 0x00BBGGRR).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct SysColors {
    pub(super) window: u32,         // фон окна
    pub(super) window_text: u32,    // текст окна
    pub(super) highlight: u32,      // выделение
    pub(super) highlight_text: u32, // текст на выделении
    pub(super) btn_face: u32,       // фон кнопки
    pub(super) btn_text: u32,       // текст кнопки
    pub(super) gray_text: u32,      // недоступный текст
    pub(super) hotlight: u32,       // ссылка и то, на что навели мышь
}

#[cfg(test)]
impl SysColors {
    /// Подставные системные цвета для тестов: белое на чёрном (как контрастная тема «Ночное небо»)
    /// или чёрное на белом (как «Пустыня»).
    pub(super) fn fake(white_on_black: bool) -> SysColors {
        let rgb = |r: u32, g: u32, b: u32| r | (g << 8) | (b << 16);
        if white_on_black {
            SysColors {
                window: rgb(0, 0, 0),
                window_text: rgb(255, 255, 255),
                highlight: rgb(26, 235, 255),
                highlight_text: rgb(0, 0, 0),
                btn_face: rgb(0, 0, 0),
                btn_text: rgb(255, 255, 0),
                gray_text: rgb(63, 242, 63),
                hotlight: rgb(128, 128, 255),
            }
        } else {
            SysColors {
                window: rgb(255, 255, 255),
                window_text: rgb(0, 0, 0),
                highlight: rgb(55, 0, 110),
                highlight_text: rgb(255, 255, 255),
                btn_face: rgb(255, 255, 255),
                btn_text: rgb(0, 0, 0),
                gray_text: rgb(96, 0, 0),
                hotlight: rgb(0, 0, 159),
            }
        }
    }
}

/// Настройки Windows, от которых зависит вид и поведение окна.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Sys {
    pub(super) light: bool,                 // у приложений Windows светлый режим
    pub(super) contrast: Option<SysColors>, // включена высокая контрастность — её цвета
    pub(super) text: f32,                   // «Размер текста»: 1.0 (100 %) … 2.25 (225 %)
    pub(super) animate: bool,               // анимации в Windows включены
}

impl Sys {
    /// Обычный режим: тёмная тема, контрастность выключена, текст 100 %, анимации включены.
    #[cfg(test)]
    pub(super) const PLAIN: Sys = Sys {
        light: false,
        contrast: None,
        text: 1.0,
        animate: true,
    };
}

thread_local! {
    // Последний ответ Windows и срок его годности (None — бессрочно: так делают тесты).
    static CACHE: Cell<Option<(Option<Instant>, Sys)>> = const { Cell::new(None) };
}

/// Настройки Windows. Спрашиваем не чаще раза в секунду: кадры анимации идут десятки раз в секунду,
/// а каждый вопрос — это поход в реестр. Когда Windows сама сообщает о перемене, запас
/// сбрасывается сразу (forget).
pub(super) fn get() -> Sys {
    CACHE.with(|c| match c.get() {
        Some((until, sys)) if until.is_none_or(|t| Instant::now() < t) => sys,
        _ => {
            let sys = Sys {
                light: read_light(),
                contrast: read_contrast(),
                text: text_factor(read_text_scale()),
                animate: animations_on(read_animations()),
            };
            c.set(Some((Some(Instant::now() + Duration::from_secs(1)), sys)));
            sys
        }
    })
}

/// Windows сообщила, что настройки поменялись, — в следующий раз спросить заново.
pub(super) fn forget() {
    CACHE.with(|c| c.set(None));
}

/// Для тестов: считать, что настройки Windows — такие (саму Windows не спрашиваем и не меняем).
#[cfg(test)]
pub(super) fn pretend(sys: Sys) {
    CACHE.with(|c| c.set(Some((None, sys))));
}

// ---------------- чтение настроек Windows ----------------

/// Число (DWORD) из реестра текущего пользователя; None — параметра нет или он другого типа.
fn read_dword(key: &str, name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut v: u32 = 0;
    let mut size: u32 = 4;
    // SAFETY: RegGetValueW пишет в `v` не больше `size` байт — это ровно 4 байта под DWORD;
    // обе строки (ключ и имя) — UTF-16 с нулём на конце и живут до конца вызова.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut v as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    (r == 0).then_some(v)
}

/// Светлая ли тема приложений в Windows.
fn read_light() -> bool {
    read_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        "AppsUseLightTheme",
    ) == Some(1)
}

/// «Размер текста» из специальных возможностей, в процентах (100–225). None — настройку не трогали.
fn read_text_scale() -> Option<u32> {
    read_dword("Software\\Microsoft\\Accessibility", "TextScaleFactor")
}

/// Включены ли анимации в окнах («Показывать анимацию в Windows»). None — Windows не ответила.
fn read_animations() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on: i32 = 1;
    // SAFETY: для SPI_GETCLIENTAREAANIMATION Windows пишет по указателю одно число BOOL (4 байта) —
    // ровно столько занимает `on`.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut i32 as *mut c_void, 0) };
    (ok != 0).then_some(on != 0)
}

/// Цвета высокой контрастности, если она сейчас включена.
fn read_contrast() -> Option<SysColors> {
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST};
    // SAFETY: HIGHCONTRASTW — простая структура (нули корректны), её размер записан в cbSize и
    // передан вторым параметром — больше Windows не запишет. Строку из неё (название темы) не читаем.
    let on = unsafe {
        let mut hc: HIGHCONTRASTW = std::mem::zeroed();
        hc.cbSize = std::mem::size_of::<HIGHCONTRASTW>() as u32;
        let ok = SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, &mut hc as *mut HIGHCONTRASTW as *mut c_void, 0);
        ok != 0 && hc.dwFlags & HCF_HIGHCONTRASTON != 0
    };
    if !on {
        return None;
    }
    // SAFETY: GetSysColor принимает номер цвета и возвращает число; памяти не касается.
    let color = |i: SYS_COLOR_INDEX| unsafe { GetSysColor(i) } & 0x00FF_FFFF;
    Some(SysColors {
        window: color(COLOR_WINDOW),
        window_text: color(COLOR_WINDOWTEXT),
        highlight: color(COLOR_HIGHLIGHT),
        highlight_text: color(COLOR_HIGHLIGHTTEXT),
        btn_face: color(COLOR_BTNFACE),
        btn_text: color(COLOR_BTNTEXT),
        gray_text: color(COLOR_GRAYTEXT),
        hotlight: color(COLOR_HOTLIGHT),
    })
}

// ---------------- чистая логика ----------------

/// Анимировать ли переходы: да, пока Windows прямо не сказала, что анимации выключены.
pub(super) fn animations_on(setting: Option<bool>) -> bool {
    setting.unwrap_or(true)
}

/// Множитель размера текста по значению из реестра. Windows разрешает 100–225 %; чего-то другого
/// там быть не должно, но реестру на слово не верим: всё вне этих границ прижимаем к ним.
pub(super) fn text_factor(percent: Option<u32>) -> f32 {
    percent.unwrap_or(100).clamp(100, 225) as f32 / 100.0
}

/// Наименьший размер окна (в точках макета, при 100 %), на который рассчитана раскладка:
/// меню слева и колонка настроек. Меньше окно сделать нельзя (см. WM_GETMINMAXINFO).
pub(super) const MIN_W: f32 = 760.0;
pub(super) const MIN_H: f32 = 480.0;

/// Во сколько раз увеличить всё содержимое окна ради крупного текста.
/// `text` — множитель «Размера текста» (1.0–2.25), `w` и `h` — размер окна в точках макета.
///
/// Вместе с буквами растёт всё, что от них зависит (строки, кнопки, карточки, меню), — как при
/// увеличении страницы в браузере: так текст не вылезает из своих мест. Но увеличенная раскладка
/// должна помещаться в окно, поэтому увеличение ограничено тем, во сколько раз окно больше
/// наименьшего: в маленьком окне текст вырастет настолько, насколько влезает, в большом — полностью.
/// Шаг 0,05 — чтобы при растягивании окна шрифты не пересоздавались на каждую точку.
pub(super) fn zoom(text: f32, w: f32, h: f32) -> f32 {
    let fit = (w / MIN_W).min(h / MIN_H);
    let z = text.min(fit).max(1.0);
    // само значение настройки отдаём как есть (не обязательно кратное 0,05), ограниченное — шагами
    if z >= text {
        text.max(1.0)
    } else {
        (z * 20.0).floor() / 20.0
    }
}

/// Итоговый масштаб окна: масштаб экрана (DPI / 96), умноженный на увеличение ради крупного текста.
/// `cw` и `ch` — размер окна в точках экрана. При «Размере текста» 100 % это ровно масштаб экрана.
pub(super) fn effective(dpi_s: f32, text: f32, cw: i32, ch: i32) -> f32 {
    dpi_s * zoom(text, cw as f32 / dpi_s, ch as f32 / dpi_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_scale_from_the_registry_becomes_a_factor() {
        assert_eq!(text_factor(None), 1.0, "настройку не трогали — обычный размер");
        assert_eq!(text_factor(Some(100)), 1.0);
        assert_eq!(text_factor(Some(150)), 1.5);
        assert_eq!(text_factor(Some(225)), 2.25);
        // мусор в реестре: меньше 100 и больше 225 Windows сама не ставит
        assert_eq!(text_factor(Some(0)), 1.0);
        assert_eq!(text_factor(Some(99)), 1.0);
        assert_eq!(text_factor(Some(226)), 2.25);
        assert_eq!(text_factor(Some(u32::MAX)), 2.25);
    }

    #[test]
    fn normal_text_size_never_zooms() {
        // при 100 % масштаб окна — ровно масштаб экрана, каким бы ни было окно: вид не меняется
        for (w, h) in [(960, 660), (760, 480), (300, 200), (3840, 2160), (64, 64)] {
            for dpi_s in [1.0, 1.25, 1.5, 2.0, 3.5] {
                assert_eq!(effective(dpi_s, 1.0, w, h), dpi_s, "окно {w}×{h}, экран {dpi_s}");
            }
        }
        assert_eq!(zoom(1.0, 960.0, 660.0), 1.0);
        assert_eq!(zoom(0.5, 960.0, 660.0), 1.0, "меньше обычного текст не делаем");
    }

    #[test]
    fn large_text_zooms_as_far_as_the_window_allows() {
        // окно достаточно большое — увеличение полное
        assert_eq!(zoom(1.5, 1440.0, 990.0), 1.5);
        assert_eq!(zoom(2.25, 2160.0, 1485.0), 2.25);
        assert_eq!(zoom(1.5, 1140.0, 720.0), 1.5, "ровно в полтора раза больше наименьшего");
        // обычное окно 960×660 больше наименьшего в 1,26 раза по ширине — столько и получит (шаг 0,05)
        assert_eq!(zoom(2.25, 960.0, 660.0), 1.25);
        assert_eq!(zoom(1.5, 960.0, 660.0), 1.25);
        // решает та сторона, по которой окно теснее
        assert_eq!(zoom(2.25, 3000.0, 720.0), 1.5, "высоты хватает только на 1,5");
        assert_eq!(zoom(2.25, 1140.0, 3000.0), 1.5, "ширины хватает только на 1,5");
        // окно наименьшего размера и меньше — без увеличения, но и без уменьшения
        assert_eq!(zoom(2.25, 760.0, 480.0), 1.0);
        assert_eq!(zoom(2.25, 100.0, 100.0), 1.0);
        // увеличенная раскладка всегда помещается: окно в точках макета не меньше наименьшего
        for w in (760..2400).step_by(37) {
            for h in (480..1600).step_by(53) {
                for text in [1.0, 1.15, 1.5, 2.0, 2.25] {
                    let z = zoom(text, w as f32, h as f32);
                    assert!((1.0..=text).contains(&z), "окно {w}×{h}, текст {text}: {z}");
                    assert!(w as f32 / z >= MIN_W - 0.01 && h as f32 / z >= MIN_H - 0.01, "окно {w}×{h}: {z}");
                }
            }
        }
    }

    #[test]
    fn zoom_multiplies_the_screen_scale() {
        // экран 150 %, текст 150 %: окно 2160×1485 точек экрана — это 1440×990 точек макета
        assert_eq!(effective(1.5, 1.5, 2160, 1485), 2.25);
        // то же окно на экране 100 % — места больше, чем нужно
        assert_eq!(effective(1.0, 1.5, 2160, 1485), 1.5);
        // тесное окно: масштаб экрана остаётся, увеличение текста ужимается
        assert_eq!(effective(2.0, 2.25, 1920, 1320), 2.0 * 1.25);
    }

    #[test]
    fn animations_stay_on_unless_windows_says_otherwise() {
        assert!(animations_on(Some(true)));
        assert!(!animations_on(Some(false)));
        assert!(animations_on(None), "Windows не ответила — ведём себя как раньше");
    }

    #[test]
    fn settings_are_asked_once_and_remembered() {
        // подставной ответ отдаётся как есть — Windows не спрашиваем
        let fake = Sys {
            light: true,
            contrast: None,
            text: 1.5,
            animate: false,
        };
        pretend(fake);
        assert_eq!(get(), fake);
        assert_eq!(get(), fake);
        // после forget — настоящий ответ Windows: что бы там ни стояло, значения осмысленные
        forget();
        let real = get();
        assert!((1.0..=2.25).contains(&real.text), "размер текста {}", real.text);
        assert_eq!(get(), real, "второй раз подряд — тот же ответ из запаса");
        if let Some(c) = real.contrast {
            assert!(c.window != c.window_text, "в контрастной теме текст отличается от фона");
        }
    }

    #[test]
    fn reading_windows_settings_does_not_fail() {
        // только читаем: ничего не меняем и не требуем, чтобы настройка была какой-то определённой
        let _ = read_light();
        let _ = read_animations();
        let _ = read_contrast();
        if let Some(p) = read_text_scale() {
            assert!((50..=500).contains(&p), "размер текста в реестре: {p}");
        }
        assert_eq!(read_dword("Software\\Hora-no-such-key-for-tests", "nothing"), None);
    }
}
