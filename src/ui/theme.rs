// Цвета окна настроек: палитры (тёмная, светлая, высокая контрастность), выбор палитры,
// расчёт контраста по WCAG и окраска заголовка окна.
use super::access::{self, SysColors};
use crate::app::with_app;
use crate::config::UiTheme;
use std::cell::Cell;
use std::ffi::c_void;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER};

pub(super) const fn rgb(r: u32, g: u32, b: u32) -> u32 {
    r | (g << 8) | (b << 16) // COLORREF для GDI
}
pub(super) const fn argb(r: u32, g: u32, b: u32) -> u32 {
    0xFF00_0000 | (r << 16) | (g << 8) | b // цвет для GDI+
}
/// Цвет текста GDI (0x00BBGGRR) → цвет GDI+ (0xAARRGGBB).
pub(super) fn argb_of(c: u32) -> u32 {
    0xFF00_0000 | ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

// ---------------- палитра: все цвета окна в одном месте ----------------

/// Все цвета окна. Заливки и линии — в виде GDI+ (0xAARRGGBB), цвета текста (поля t_*) — в виде
/// GDI (0x00BBGGRR): фигуры рисует GDI+, а текст — обычный GDI.
///
/// Палитр три: тёмная, светлая и «высокая контрастность» — последняя собирается из системных
/// цветов Windows (см. `Palette::contrast`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Palette {
    pub(super) bg: u32,           // фон окна
    pub(super) sidebar: u32,      // фон бокового меню
    pub(super) card: u32,         // карточка
    pub(super) card_hover: u32,   // карточка-переключатель и «таблетка» под мышью
    pub(super) border: u32,       // тонкая рамка «таблеток» (украшение: элемент узнают по подписи)
    pub(super) field_border: u32, // рамка поля ввода — по ней поле и находят
    pub(super) accent: u32,       // выбранное и главные кнопки
    pub(super) accent_hover: u32,
    pub(super) danger: u32, // опасная кнопка («Выйти»)
    pub(super) danger_hover: u32,
    pub(super) btn: u32, // обычная кнопка
    pub(super) btn_hover: u32,
    pub(super) btn_border: u32,
    pub(super) switch_off: u32, // рамка выключенного переключателя
    pub(super) knob_off: u32,   // его ручка
    pub(super) knob_on: u32,    // ручка включённого переключателя и точка выбранной клетки — на цвете акцента
    pub(super) slider_knob: u32,
    pub(super) track: u32,       // пустая часть дорожки ползунка
    pub(super) swatch_ring: u32, // ободок образца цвета
    pub(super) hover_ring: u32,  // кольцо вокруг образца под мышью
    pub(super) grid_cell: u32,   // клетка сетки положений
    pub(super) grid_dot: u32,    // точка в ней
    pub(super) mon_frame: u32,   // рамка монитора без часов
    pub(super) scrollbar: u32,
    pub(super) nav_active: u32, // строка открытого раздела в меню
    pub(super) nav_hover: u32,
    pub(super) nav_icon_on: u32, // значок открытого раздела
    pub(super) focus_ring: u32,  // рамка фокуса клавиатуры
    pub(super) tag: u32,         // плашка с подписью поверх картинки
    pub(super) over: u32,        // круглая кнопка поверх миниатюры обоев
    pub(super) over_hover: u32,
    pub(super) over_icon: u32,
    /// Рамка вокруг каждого элемента. Только в высокой контрастности: там элементы различают по
    /// рамкам, а не по оттенку заливки. В обычных темах — None, и ничего лишнего не рисуется.
    pub(super) outline: Option<u32>,
    pub(super) hot: u32, // рамка элемента под мышью (нужна только вместе с outline)
    pub(super) t_main: u32,
    pub(super) t_sec: u32,       // подсказки и второстепенный текст
    pub(super) t_off: u32,       // то, что пока недоступно («Загрузка…»)
    pub(super) t_on_accent: u32, // текст на цвете акцента
    pub(super) t_on_danger: u32, // текст на опасной кнопке
    pub(super) t_btn: u32,       // текст обычной кнопки
    pub(super) t_error: u32,
    pub(super) t_nav_on: u32, // название открытого раздела в меню
    pub(super) t_tag: u32,    // подпись на плашке поверх картинки
}

/// «Чернила» тёмной темы: тёмно-синий цвет бокового меню. Им же пишем на оранжевых кнопках:
/// белый на оранжевом давал контраст 2,96:1 при норме 4,5:1 (WCAG), тёмный даёт 6:1.
const INK: (u32, u32, u32) = (20, 23, 32);

impl Palette {
    /// Тёмная тема — «чернильная»: мягкий тёмно-синий вместо чёрного (как штрихи гор в логотипе),
    /// приглушённый текст и закатно-оранжевый акцент (как солнце в логотипе).
    pub(super) const DARK: Palette = Palette {
        bg: argb(26, 30, 41),
        sidebar: argb(INK.0, INK.1, INK.2),
        card: argb(34, 39, 54),
        card_hover: argb(42, 48, 66),
        border: argb(52, 60, 82),
        field_border: argb(116, 125, 150),
        accent: argb(232, 118, 58),
        accent_hover: argb(242, 140, 84),
        danger: argb(222, 88, 96),
        danger_hover: argb(238, 108, 116),
        btn: argb(26, 30, 41),
        btn_hover: argb(42, 48, 66),
        btn_border: argb(52, 60, 82),
        switch_off: argb(116, 125, 150),
        knob_off: argb(158, 165, 188),
        knob_on: argb(INK.0, INK.1, INK.2),
        slider_knob: argb(255, 255, 255),
        track: argb(106, 115, 142),
        swatch_ring: argb(106, 115, 142),
        hover_ring: argb(124, 133, 160),
        grid_cell: argb(42, 48, 66),
        grid_dot: argb(124, 133, 160),
        mon_frame: argb(106, 115, 142),
        scrollbar: argb(98, 107, 134),
        nav_active: argb(38, 44, 62),
        nav_hover: argb(29, 34, 47),
        nav_icon_on: argb(232, 118, 58),
        // почти белая: заметна на фоне окна, карточек и бокового меню. Цвет акцента не годится:
        // рамка вокруг выбранной «таблетки» (она сама цвета акцента) с ней бы сливалась
        focus_ring: argb(244, 245, 250),
        tag: argb(16, 16, 20),
        over: 0xB014_161C,
        over_hover: 0xE014_161C,
        over_icon: 0xFFFF_FFFF,
        outline: None,
        hot: 0,
        t_main: rgb(233, 234, 240),
        t_sec: rgb(152, 160, 182),
        t_off: rgb(152, 160, 182),
        t_on_accent: rgb(INK.0, INK.1, INK.2),
        t_on_danger: rgb(INK.0, INK.1, INK.2),
        t_btn: rgb(233, 234, 240),
        t_error: rgb(246, 132, 128),
        t_nav_on: rgb(233, 234, 240),
        t_tag: rgb(236, 236, 241),
    };

    /// Светлая тема.
    pub(super) const LIGHT: Palette = Palette {
        bg: argb(243, 243, 246),
        sidebar: argb(232, 233, 238),
        card: argb(255, 255, 255),
        card_hover: argb(240, 242, 248),
        border: argb(216, 218, 226),
        field_border: argb(128, 128, 140),
        accent: argb(48, 98, 226),
        // под мышью синяя и красная кнопки темнеют, а не светлеют: на посветлевших белый текст
        // терял контраст (4,12:1 и 3,91:1 при норме 4,5:1)
        accent_hover: argb(40, 88, 212),
        danger: argb(206, 58, 58),
        danger_hover: argb(190, 48, 48),
        btn: argb(243, 243, 246),
        btn_hover: argb(240, 242, 248),
        btn_border: argb(216, 218, 226),
        switch_off: argb(128, 128, 140),
        knob_off: argb(110, 110, 122),
        knob_on: argb(255, 255, 255),
        slider_knob: argb(255, 255, 255),
        track: argb(142, 144, 154),
        swatch_ring: argb(142, 144, 154),
        hover_ring: argb(130, 130, 142),
        grid_cell: argb(236, 237, 242),
        grid_dot: argb(130, 130, 142),
        mon_frame: argb(142, 144, 154),
        scrollbar: argb(134, 136, 146),
        nav_active: argb(255, 255, 255),
        nav_hover: argb(244, 245, 249),
        nav_icon_on: argb(48, 98, 226),
        focus_ring: argb(20, 22, 30), // почти чёрная
        tag: argb(16, 16, 20),
        over: 0xB014_161C,
        over_hover: 0xE014_161C,
        over_icon: 0xFFFF_FFFF,
        outline: None,
        hot: 0,
        t_main: rgb(26, 26, 32),
        t_sec: rgb(98, 98, 110),
        t_off: rgb(98, 98, 110),
        t_on_accent: rgb(255, 255, 255),
        t_on_danger: rgb(255, 255, 255),
        t_btn: rgb(26, 26, 32),
        t_error: rgb(196, 46, 46),
        t_nav_on: rgb(26, 26, 32),
        t_tag: rgb(236, 236, 241),
    };

    /// Обычная тема: светлая или тёмная.
    pub(super) const fn plain(light: bool) -> Palette {
        if light {
            Palette::LIGHT
        } else {
            Palette::DARK
        }
    }

    /// Высокая контрастность: все цвета — из системных, своих оттенков нет.
    /// Чистая функция: какие цвета дали, из тех палитра и сложится (тест подставляет свои).
    ///
    /// Правила те же, что у стандартных элементов Windows в контрастных темах:
    ///   фон окна, меню и карточек — «фон окна»; текст и значки — «текст окна»;
    ///   выбранное и включённое — «выделение» с «текстом на выделении»;
    ///   кнопки — «фон кнопки» с «текстом кнопки»;
    ///   недоступное — «недоступный текст»; элемент под мышью — рамка цвета «ссылки»;
    ///   у каждого элемента — рамка цвета текста (outline): оттенков заливки тут нет.
    pub(super) fn contrast(sys: &SysColors) -> Palette {
        let (window, text) = (argb_of(sys.window), argb_of(sys.window_text));
        let (sel, on_sel) = (argb_of(sys.highlight), argb_of(sys.highlight_text));
        Palette {
            bg: window,
            sidebar: window,
            card: window,
            card_hover: window,
            border: text,
            field_border: text,
            accent: sel,
            accent_hover: sel,
            danger: sel,
            danger_hover: sel,
            btn: argb_of(sys.btn_face),
            btn_hover: argb_of(sys.btn_face),
            btn_border: argb_of(sys.btn_text),
            switch_off: text,
            knob_off: text,
            knob_on: on_sel,
            slider_knob: text,
            track: text,
            swatch_ring: text,
            hover_ring: argb_of(sys.hotlight),
            grid_cell: window,
            grid_dot: text,
            mon_frame: argb_of(sys.gray_text),
            scrollbar: text,
            nav_active: sel,
            nav_hover: window,
            nav_icon_on: on_sel,
            focus_ring: text,
            tag: window,
            over: window,
            over_hover: window,
            over_icon: text,
            outline: Some(text),
            hot: argb_of(sys.hotlight),
            t_main: sys.window_text,
            t_sec: sys.window_text,
            t_off: sys.gray_text,
            t_on_accent: sys.highlight_text,
            t_on_danger: sys.highlight_text,
            t_btn: sys.btn_text,
            // красного в контрастных темах нет: ошибку отличают слова («Ошибка: …»), а не цвет
            t_error: sys.window_text,
            t_nav_on: sys.highlight_text,
            t_tag: sys.window_text,
        }
    }

    /// Палитра по настройкам: высокая контрастность Windows важнее выбранной темы окна.
    pub(super) fn of(light: bool, contrast: Option<&SysColors>) -> Palette {
        match contrast {
            Some(sys) => Palette::contrast(sys),
            None => Palette::plain(light),
        }
    }
}

thread_local! {
    // палитра, которой рисуется текущий кадр
    static PALETTE: Cell<Palette> = const { Cell::new(Palette::DARK) };
}

/// Палитра текущего кадра.
pub(super) fn palette() -> Palette {
    PALETTE.with(|p| p.get())
}

/// Дальше рисуем этой палитрой.
pub(super) fn set_palette(p: Palette) {
    PALETTE.with(|c| c.set(p));
}

/// Выбирает палитру кадра по настройке темы окна и настройкам Windows.
pub(super) fn apply(setting: UiTheme) {
    set_palette(Palette::of(is_light(setting), access::get().contrast.as_ref()));
}

// Короткие имена для цветов текущей палитры — ими пользуется весь код рисования.
macro_rules! colors {
    ($($name:ident),* $(,)?) => {
        $( pub(super) fn $name() -> u32 { palette().$name } )*
    };
}
colors!(
    bg,
    sidebar,
    card,
    card_hover,
    border,
    field_border,
    accent,
    accent_hover,
    danger,
    danger_hover
);
colors!(
    btn,
    btn_hover,
    btn_border,
    switch_off,
    knob_off,
    knob_on,
    slider_knob,
    track,
    swatch_ring,
    hover_ring
);
colors!(
    grid_cell,
    grid_dot,
    mon_frame,
    scrollbar,
    nav_active,
    nav_hover,
    nav_icon_on,
    focus_ring,
    tag
);
colors!(over, over_hover, over_icon, hot);
colors!(t_main, t_sec, t_off, t_on_accent, t_on_danger, t_btn, t_error, t_nav_on, t_tag);

/// Рамка элементов в высокой контрастности (в обычных темах её нет).
pub(super) fn outline() -> Option<u32> {
    palette().outline
}

// Тонкая линия между элементом и рамкой фокуса — цвет фона окна, противоположный рамке по яркости:
// на пёстрой миниатюре обоев видна хотя бы одна из двух линий.
pub(super) fn focus_gap() -> u32 {
    bg()
}

/// Тема по настройке: auto — как у приложений Windows (светлый/тёмный режим).
pub(super) fn is_light(setting: UiTheme) -> bool {
    match setting {
        UiTheme::Light => true,
        UiTheme::Dark => false,
        UiTheme::Auto => access::get().light,
    }
}

// ---------------- контраст по WCAG ----------------

/// Относительная яркость цвета (0 — чёрный, 1 — белый) по формуле WCAG 2.x.
/// Цвет — 0xRRGGBB (старший байт не учитывается).
#[cfg(test)]
pub(super) fn luminance(rgb: u32) -> f64 {
    let ch = |sh: u32| {
        let v = ((rgb >> sh) & 0xFF) as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

/// Контраст двух цветов по WCAG: от 1 (одинаковые) до 21 (чёрный на белом). Порядок не важен.
/// Норма: 4,5 для обычного текста, 3 — для крупного текста, значков и значимых границ.
/// Нужна только проверке палитр (тест every_text_and_sign_is_readable_in_both_themes).
#[cfg(test)]
pub(super) fn contrast_ratio(a: u32, b: u32) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Перекрашивает заголовок окна под тему.
// SAFETY: вызывающий передаёт живое окно (hwnd) из его потока. DwmSetWindowAttribute читает
// по 4 байта из локальных переменных — столько же заявлено последним параметром.
pub(super) unsafe fn apply_titlebar(hwnd: HWND) {
    let setting = with_app(|a| a.cfg.ui_theme).unwrap_or_default();
    // в высокой контрастности заголовок рисует сама Windows своими цветами — свои не навязываем
    let own_dark = !is_light(setting) && access::get().contrast.is_none();
    let dark: i32 = own_dark as i32;
    windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const c_void, 4);
    // Windows 11: заголовок окна — в цвет бокового меню тёмной темы (без серой полосы сверху);
    // у светлой — обычный системный (0xFFFFFFFF = «по умолчанию»)
    let (caption, text): (u32, u32) = if own_dark {
        (rgb(INK.0, INK.1, INK.2), Palette::DARK.t_main)
    } else {
        (0xFFFF_FFFF, 0xFFFF_FFFF)
    };
    windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, 35, &caption as *const u32 as *const c_void, 4);
    windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(hwnd, 36, &text as *const u32 as *const c_void, 4);
    // заставляем Windows перерисовать рамку окна
    SetWindowPos(
        hwnd,
        std::ptr::null_mut(),
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
    );
}

/// Плавное смешивание двух цветов (ARGB), t от 0 до 1.
pub(super) fn mix_argb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |sh: u32| -> u32 {
        let (x, y) = (((a >> sh) & 0xFF) as f32, ((b >> sh) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32) << sh
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::super::access::Sys;
    use super::*;

    #[test]
    fn gdi_and_gdiplus_colors_keep_their_byte_order() {
        // GDI: 0x00BBGGRR; GDI+: 0xAARRGGBB, всегда непрозрачный
        assert_eq!(rgb(0x11, 0x22, 0x33), 0x0033_2211);
        assert_eq!(argb(0x11, 0x22, 0x33), 0xFF11_2233);
        assert_eq!(rgb(0, 0, 0), 0);
        assert_eq!(rgb(255, 255, 255), 0x00FF_FFFF);
        assert_eq!(argb(0, 0, 0), 0xFF00_0000);
        assert_eq!(argb(255, 255, 255), 0xFFFF_FFFF);
    }

    #[test]
    fn argb_of_turns_a_gdi_color_into_the_same_gdiplus_color() {
        assert_eq!(argb_of(rgb(0x11, 0x22, 0x33)), argb(0x11, 0x22, 0x33));
        assert_eq!(argb_of(rgb(255, 0, 0)), 0xFFFF_0000);
        assert_eq!(argb_of(rgb(0, 0, 255)), 0xFF00_00FF);
        assert_eq!(argb_of(0), 0xFF00_0000);
        // мусор в старшем байте цвета GDI в результат не попадает
        assert_eq!(argb_of(0xAB33_2211), 0xFF11_2233);
    }

    #[test]
    fn colors_follow_the_current_palette() {
        // у каждого теста свой поток, а значит и своя палитра: сначала тёмная
        assert_eq!(palette(), Palette::DARK);
        assert_eq!(
            (bg(), accent(), t_main()),
            (argb(26, 30, 41), argb(232, 118, 58), rgb(233, 234, 240))
        );
        set_palette(Palette::LIGHT);
        assert_eq!(
            (bg(), card(), accent()),
            (argb(243, 243, 246), argb(255, 255, 255), argb(48, 98, 226))
        );
        assert_ne!(Palette::DARK.t_main, Palette::LIGHT.t_main, "цвет текста тоже свой у каждой темы");
        assert_eq!(focus_gap(), bg(), "зазор у рамки фокуса — цвета фона окна");
        set_palette(Palette::plain(false));
        assert_eq!(palette(), Palette::DARK);
        assert_eq!(Palette::plain(true), Palette::LIGHT);
        // в обычных темах лишних рамок нет — их рисует только высокая контрастность
        assert_eq!((Palette::DARK.outline, Palette::LIGHT.outline), (None, None));
        assert_eq!(outline(), None);
    }

    #[test]
    fn explicit_theme_does_not_ask_windows() {
        assert!(is_light(UiTheme::Light));
        assert!(!is_light(UiTheme::Dark));
        // «как в Windows»: берём ответ Windows (здесь — подставной)
        access::pretend(Sys { light: true, ..Sys::PLAIN });
        assert!(is_light(UiTheme::Auto));
        assert!(is_light(UiTheme::default()), "незнакомое слово в файле — то же, что auto");
        access::pretend(Sys::PLAIN);
        assert!(!is_light(UiTheme::Auto));
    }

    #[test]
    fn mix_argb_blends_every_channel() {
        let (a, b) = (0x0000_0000, 0xFFC8_6432);
        assert_eq!(mix_argb(a, b, 0.0), a);
        assert_eq!(mix_argb(a, b, 1.0), b);
        assert_eq!(mix_argb(a, b, 0.5), 0x8064_3219);
        // за пределами 0..1 — крайние цвета, а не «перелёт»
        assert_eq!(mix_argb(a, b, -3.0), a);
        assert_eq!(mix_argb(a, b, 7.0), b);
        // смешивание с самим собой ничего не меняет
        assert_eq!(mix_argb(0xFF12_3456, 0xFF12_3456, 0.37), 0xFF12_3456);
        // в обратную сторону — та же середина
        assert_eq!(mix_argb(0xFF00_00FF, 0xFF00_0001, 0.5), 0xFF00_0080);
    }

    // ---------- контраст (WCAG) ----------

    #[test]
    fn contrast_ratio_matches_the_wcag_formula() {
        let (black, white) = (0x000000, 0xFFFFFF);
        assert_eq!(luminance(black), 0.0);
        assert!((luminance(white) - 1.0).abs() < 1e-9);
        assert!((contrast_ratio(black, white) - 21.0).abs() < 1e-9, "чёрный на белом — 21:1");
        assert_eq!(contrast_ratio(white, white), 1.0);
        assert_eq!(contrast_ratio(black, white), contrast_ratio(white, black), "порядок не важен");
        // известные значения: серый #777 на белом — 4,48 (чуть не дотягивает до нормы), #767676 — 4,54
        assert!((contrast_ratio(0x777777, white) - 4.48).abs() < 0.005);
        assert!((contrast_ratio(0x767676, white) - 4.54).abs() < 0.005);
        // чистые красный, зелёный и синий на белом
        assert!((contrast_ratio(0xFF0000, white) - 4.0).abs() < 0.005);
        assert!((contrast_ratio(0x00FF00, white) - 1.37).abs() < 0.005);
        assert!((contrast_ratio(0x0000FF, white) - 8.59).abs() < 0.005);
        // старший байт (непрозрачность) не учитывается
        assert_eq!(contrast_ratio(0xFF12_3456, white), contrast_ratio(0x0012_3456, white));
        // то, из-за чего правили тёмную тему: белый на оранжевой кнопке
        assert!((contrast_ratio(white, 0xE8763A) - 2.96).abs() < 0.01);
    }

    /// Цвет палитры в виде 0xRRGGBB: заливки уже такие, цвета текста (GDI) переворачиваем.
    fn fill(c: u32) -> u32 {
        c & 0x00FF_FFFF
    }
    fn ink(c: u32) -> u32 {
        argb_of(c) & 0x00FF_FFFF
    }

    /// Полупрозрачный цвет (0xAARRGGBB) поверх непрозрачного — что получится на экране.
    fn over_color(top: u32, under: u32) -> u32 {
        let a = (top >> 24) as f64 / 255.0;
        let ch = |sh: u32| ((((top >> sh) & 0xFF) as f64 * a + ((under >> sh) & 0xFF) as f64 * (1.0 - a)).round() as u32) << sh;
        ch(16) | ch(8) | ch(0)
    }

    /// Все пары «что нарисовано — на чём», которые окно на самом деле показывает:
    /// (название, цвет, фон, норма контраста).
    ///
    /// Норма 4,5 — обычный текст (шрифты 12,5–15 точек макета, в том числе полужирные заголовки
    /// карточек: по WCAG они ещё не «крупные»). Норма 3 — крупный текст (заголовок раздела 26 и
    /// название программы 20 полужирным), значки и границы, без которых элемент или его состояние
    /// не узнать.
    ///
    /// Чего здесь нет и почему — украшения, по которым ничего не узнают:
    ///   border / btn_border — тонкая рамка «таблеток» и обычных кнопок (их узнают по подписи);
    ///   заливка клеток сетки положений (в каждой клетке есть точка — она в списке);
    ///   фон строки открытого раздела (раздел отмечен полоской и значком цвета акцента — они в списке);
    ///   логотип и образцы цветов часов — это картинки, а не элементы управления.
    fn pairs(p: &Palette) -> Vec<(&'static str, u32, u32, f64)> {
        const TEXT: f64 = 4.5;
        const LARGE: f64 = 3.0;
        const SHAPE: f64 = 3.0;
        let mut list = vec![
            // --- основной текст ---
            pair("заголовок раздела на фоне окна", ink(p.t_main), fill(p.bg), LARGE),
            pair("название программы в меню", ink(p.t_main), fill(p.sidebar), LARGE),
            pair("текст на карточке", ink(p.t_main), fill(p.card), TEXT),
            pair("текст на карточке под мышью", ink(p.t_main), fill(p.card_hover), TEXT),
            pair("текст в поле города", ink(p.t_main), fill(p.bg), TEXT),
            pair("подпись обычной кнопки", ink(p.t_btn), fill(p.btn), TEXT),
            pair("подпись обычной кнопки под мышью", ink(p.t_btn), fill(p.btn_hover), TEXT),
            pair("название открытого раздела", ink(p.t_nav_on), fill(p.nav_active), TEXT),
            // --- второстепенный текст ---
            pair("подсказка под заголовком раздела", ink(p.t_sec), fill(p.bg), TEXT),
            pair("подсказка на карточке", ink(p.t_sec), fill(p.card), TEXT),
            pair("подсказка на карточке под мышью", ink(p.t_sec), fill(p.card_hover), TEXT),
            pair("название раздела в меню", ink(p.t_sec), fill(p.sidebar), TEXT),
            pair("название раздела в меню под мышью", ink(p.t_sec), fill(p.nav_hover), TEXT),
            pair("цифра занятой памяти", ink(p.t_sec), fill(p.nav_hover), TEXT),
            pair("«Загрузка…»", ink(p.t_off), fill(p.bg), LARGE),
            // --- текст на цветных кнопках и выбранных «таблетках» ---
            pair("текст на цвете акцента", ink(p.t_on_accent), fill(p.accent), TEXT),
            pair("текст на цвете акцента под мышью", ink(p.t_on_accent), fill(p.accent_hover), TEXT),
            pair("текст на опасной кнопке", ink(p.t_on_danger), fill(p.danger), TEXT),
            pair("текст на опасной кнопке под мышью", ink(p.t_on_danger), fill(p.danger_hover), TEXT),
            // --- ошибки ---
            pair("текст ошибки на карточке", ink(p.t_error), fill(p.card), TEXT),
            // --- подписи поверх картинок ---
            pair("подпись монитора на плашке", ink(p.t_tag), fill(p.tag), TEXT),
            // кружок кнопки полупрозрачный: худший случай — под ним белая картинка
            pair("значок кнопки на миниатюре", fill(p.over_icon), over_color(p.over, 0xFFFFFF), SHAPE),
            // --- значки ---
            pair("значок раздела в меню", ink(p.t_sec), fill(p.sidebar), SHAPE),
            pair("значок открытого раздела", fill(p.nav_icon_on), fill(p.nav_active), SHAPE),
            pair("значок на карточке", ink(p.t_sec), fill(p.card), SHAPE),
            pair("лупа в поле города", ink(p.t_sec), fill(p.bg), SHAPE),
            // --- состояние и границы элементов ---
            pair("выбранная «таблетка» на карточке", fill(p.accent), fill(p.card), SHAPE),
            pair("рамка выключенного переключателя", fill(p.switch_off), fill(p.card), SHAPE),
            pair("она же под мышью", fill(p.switch_off), fill(p.card_hover), SHAPE),
            pair("ручка выключенного переключателя", fill(p.knob_off), fill(p.card), SHAPE),
            pair("она же под мышью", fill(p.knob_off), fill(p.card_hover), SHAPE),
            pair("включённый переключатель на карточке", fill(p.accent), fill(p.card), SHAPE),
            pair("ручка включённого переключателя", fill(p.knob_on), fill(p.accent), SHAPE),
            pair("рамка поля города", fill(p.field_border), fill(p.card), SHAPE),
            pair("дорожка ползунка", fill(p.track), fill(p.card), SHAPE),
            pair("заполненная часть ползунка", fill(p.accent), fill(p.card), SHAPE),
            // сама ручка может быть цвета карточки (белая на белой): её видно по ободку цвета акцента
            pair("ободок ручки ползунка", fill(p.accent), fill(p.card), SHAPE),
            pair("выбранная клетка сетки положений", fill(p.accent), fill(p.bg), SHAPE),
            pair("точка выбранной клетки", fill(p.knob_on), fill(p.accent), SHAPE),
            pair("точка клетки", fill(p.grid_dot), fill(p.grid_cell), SHAPE),
            pair("точка клетки под мышью", fill(p.grid_dot), fill(p.card_hover), SHAPE),
            pair("ободок образца цвета", fill(p.swatch_ring), fill(p.card), SHAPE),
            pair("кольцо выбранного образца", fill(p.accent), fill(p.card), SHAPE),
            pair("кольцо образца под мышью", fill(p.hover_ring), fill(p.card), SHAPE),
            pair("рамка монитора с часами", fill(p.accent), fill(p.card), SHAPE),
            pair("рамка монитора без часов", fill(p.mon_frame), fill(p.card), SHAPE),
            pair("полоса прокрутки", fill(p.scrollbar), fill(p.bg), SHAPE),
            // --- рамка фокуса клавиатуры ---
            pair("рамка фокуса на фоне окна", fill(p.focus_ring), fill(p.bg), SHAPE),
            pair("рамка фокуса на карточке", fill(p.focus_ring), fill(p.card), SHAPE),
            pair("рамка фокуса в меню", fill(p.focus_ring), fill(p.sidebar), SHAPE),
        ];
        if p.outline.is_none() {
            // в высокой контрастности полоски нет: строка открытого раздела залита цветом выделения целиком
            list.push(pair("полоска открытого раздела", fill(p.accent), fill(p.nav_active), SHAPE));
        }
        list
    }

    /// Одна пара для проверки контраста: (название, цвет, фон, норма).
    fn pair(what: &'static str, fg: u32, bg: u32, need: f64) -> (&'static str, u32, u32, f64) {
        (what, fg, bg, need)
    }

    #[test]
    fn every_text_and_sign_is_readable_in_both_themes() {
        for (theme, p) in [("тёмная", Palette::DARK), ("светлая", Palette::LIGHT)] {
            let mut bad = Vec::new();
            for (what, fg, bg, need) in pairs(&p) {
                let got = contrast_ratio(fg, bg);
                if got < need {
                    bad.push(format!("{what}: {fg:06X} на {bg:06X} — {got:.2}:1 при норме {need}:1"));
                }
            }
            assert!(bad.is_empty(), "тема {theme}: не хватает контраста:\n{}", bad.join("\n"));
        }
    }

    #[test]
    fn the_brand_colors_stay_as_they_were() {
        // контраст чинили цветом текста, а не фирменными цветами: оранжевый и синий — прежние
        assert_eq!(Palette::DARK.accent, argb(232, 118, 58));
        assert_eq!(Palette::LIGHT.accent, argb(48, 98, 226));
        assert_eq!(Palette::DARK.t_on_accent, rgb(20, 23, 32), "на оранжевом пишем тёмным");
        assert_eq!(Palette::LIGHT.t_on_accent, rgb(255, 255, 255), "на синем — по-прежнему белым");
        // тёмная тема подсвечивает кнопку под мышью осветлением, светлая — затемнением
        assert!(luminance(Palette::DARK.accent_hover) > luminance(Palette::DARK.accent));
        assert!(luminance(Palette::LIGHT.accent_hover) < luminance(Palette::LIGHT.accent));
    }

    // ---------- высокая контрастность ----------

    #[test]
    fn high_contrast_palette_is_built_only_from_system_colors() {
        for white_on_black in [true, false] {
            let sys = SysColors::fake(white_on_black);
            let p = Palette::contrast(&sys);
            // фон окна, меню и карточек — один системный «фон окна»: оттенков нет
            for c in [p.bg, p.sidebar, p.card, p.card_hover, p.nav_hover, p.grid_cell] {
                assert_eq!(c, argb_of(sys.window));
            }
            // весь текст — «текст окна», выбранное — «выделение» с его текстом, кнопки — свои два цвета
            assert_eq!((p.t_main, p.t_sec, p.t_error), (sys.window_text, sys.window_text, sys.window_text));
            assert_eq!((p.accent, p.nav_active), (argb_of(sys.highlight), argb_of(sys.highlight)));
            assert_eq!(
                (p.t_on_accent, p.t_nav_on, p.t_on_danger),
                (sys.highlight_text, sys.highlight_text, sys.highlight_text)
            );
            assert_eq!(
                (p.btn, p.t_btn, p.btn_border),
                (argb_of(sys.btn_face), sys.btn_text, argb_of(sys.btn_text))
            );
            assert_eq!((p.t_off, p.mon_frame), (sys.gray_text, argb_of(sys.gray_text)));
            assert_eq!((p.hot, p.hover_ring), (argb_of(sys.hotlight), argb_of(sys.hotlight)));
            // элементы различаются рамками цвета текста
            assert_eq!(p.outline, Some(argb_of(sys.window_text)));
            // ни одного своего цвета: каждый цвет палитры — один из восьми системных
            let system: Vec<u32> = [
                sys.window,
                sys.window_text,
                sys.highlight,
                sys.highlight_text,
                sys.btn_face,
                sys.btn_text,
                sys.gray_text,
                sys.hotlight,
            ]
            .iter()
            .map(|c| argb_of(*c) & 0x00FF_FFFF)
            .collect();
            for (what, fg, bg, _) in pairs(&p) {
                // кружок на миниатюре в обычных темах полупрозрачный — здесь он сплошной
                assert!(system.contains(&fg), "{what}: цвет {fg:06X} не системный");
                assert!(system.contains(&bg), "{what}: фон {bg:06X} не системный");
            }
            assert_eq!(p.over >> 24, 0xFF, "кнопка на миниатюре — сплошная, без полупрозрачности");
            // и всё читается: у подставных тем контраст заведомо высокий
            for (what, fg, bg, need) in pairs(&p) {
                let got = contrast_ratio(fg, bg);
                assert!(got >= need, "белое на чёрном: {white_on_black}; {what}: {got:.2}:1");
            }
        }
    }

    #[test]
    fn high_contrast_wins_over_the_window_theme() {
        let sys = SysColors::fake(true);
        assert_eq!(Palette::of(true, None), Palette::LIGHT);
        assert_eq!(Palette::of(false, None), Palette::DARK);
        // контрастность включена — выбранная тема окна уже не важна
        assert_eq!(Palette::of(true, Some(&sys)), Palette::contrast(&sys));
        assert_eq!(Palette::of(false, Some(&sys)), Palette::contrast(&sys));
        // apply берёт настройки Windows (здесь — подставные) и ставит палитру кадра
        access::pretend(Sys {
            contrast: Some(sys),
            ..Sys::PLAIN
        });
        apply(UiTheme::Light);
        assert_eq!(palette(), Palette::contrast(&sys));
        assert_eq!(outline(), Some(argb(255, 255, 255)));
        access::pretend(Sys { light: true, ..Sys::PLAIN });
        apply(UiTheme::Auto);
        assert_eq!(palette(), Palette::LIGHT);
        apply(UiTheme::Dark);
        assert_eq!(palette(), Palette::DARK);
    }
}
