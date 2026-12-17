// Стили часов: какие строки показать, каким шрифтом, какого размера и с какими отступами.
// Здесь только описание («что рисовать»); расстановка — в layout, рисование — в compose.
use super::fonts::FontSpec;
use super::text::{texts, words, Texts};
use super::SysTime;
use crate::config::{Config, Lang, Style};

pub(super) struct Line {
    pub(super) text: Vec<u16>,
    pub(super) font: FontSpec,
    pub(super) spacing: i32,  // межбуквенный интервал, px
    pub(super) gap: i32,      // отступ сверху от предыдущей строки, px
    pub(super) outline: bool, // рисовать только контур букв
    pub(super) bold: f32,     // утолщение штрихов (доля размера шрифта), 0 — без утолщения
}

pub(super) enum Layout {
    Stack(Vec<Line>),
    Split {
        left: Vec<Line>,
        right: Vec<Line>,
        bar_w: i32,
        gap: i32,
        top: bool,
    },
    /// стрелочный циферблат радиусом r, под ним строки текста
    Dial {
        r: i32,
        gap: i32,
        lines: Vec<Line>,
    },
}

impl Layout {
    /// Все строки стиля подряд (у «слева | справа» — сначала левые). Номер строки в этом списке —
    /// это её номер в Item::Text и в списке замеров.
    pub(super) fn lines(&self) -> Vec<&Line> {
        match self {
            Layout::Stack(v) => v.iter().collect(),
            Layout::Split { left, right, .. } => left.iter().chain(right.iter()).collect(),
            Layout::Dial { lines, .. } => lines.iter().collect(),
        }
    }
}

/// Одна строка: шрифт `face` размером `size`, разрядка `spacing_em` — в долях размера, `gap` — отступ сверху.
pub(super) fn line(text: &str, face: String, size: i32, weight: i32, spacing_em: f32, gap: i32) -> Line {
    Line {
        text: text.encode_utf16().collect(),
        font: FontSpec {
            face,
            px: size,
            weight,
            stretch: 1.0,
        },
        spacing: (size as f32 * spacing_em).round() as i32,
        gap,
        outline: false,
        bold: 0.0,
    }
}

/// Шрифт в настройках не выбран («авто» или пусто) — его подбирает сам стиль.
pub(super) fn is_auto(font: &str) -> bool {
    font.is_empty() || font.eq_ignore_ascii_case("auto")
}

/// Собирает строки и шрифты для выбранного стиля. `k` — базовая единица размера (высота экрана × масштаб).
pub(super) fn build(cfg: &Config, st: &SysTime, k: f32) -> Layout {
    let kit = Kit {
        cfg,
        st,
        en: cfg.lang == Lang::En,
        k,
        t: texts(cfg, st),
    };
    match cfg.style {
        Style::Minimal => kit.minimal(),
        Style::Split => kit.split(),
        Style::Vertical => kit.vertical(),
        Style::Words => kit.words(),
        Style::Calendar => kit.calendar(),
        Style::Outline => kit.outline(),
        Style::Poster => kit.poster(),
        Style::Line => kit.one_line(),
        Style::Techno => kit.techno(),
        Style::Pixel => kit.pixel(),
        Style::Block => kit.block(),
        Style::Analog => kit.analog(),
        Style::Photo => kit.photo(),
        Style::Hero => kit.hero(),
    }
}

/// Общее для всех стилей: настройки, время, язык, единица размера и готовые тексты.
struct Kit<'a> {
    cfg: &'a Config,
    st: &'a SysTime,
    en: bool,
    k: f32,
    t: Texts,
}

impl Kit<'_> {
    /// Размер в точках: доля от базовой единицы, но не мельче 6.
    fn px(&self, f: f32) -> i32 {
        ((self.k * f).round() as i32).max(6)
    }

    /// Шрифт крупной строки: выбранный в настройках, а при «авто» — свой для английского и русского.
    fn big_face(&self, def_en: &str, def_ru: &str) -> String {
        if is_auto(&self.cfg.font) {
            if self.en {
                def_en.into()
            } else {
                def_ru.into()
            }
        } else {
            self.cfg.font.clone()
        }
    }

    /// Шрифт подписей.
    fn small_face(&self) -> String {
        if is_auto(&self.cfg.font2) {
            "Bahnschrift".into()
        } else {
            self.cfg.font2.clone()
        }
    }

    /// Время вместе с AM/PM (в 24-часовом формате — просто время).
    fn time_ampm(&self) -> String {
        if self.t.ampm.is_empty() {
            self.t.time.clone()
        } else {
            format!("{} {}", self.t.time, self.t.ampm)
        }
    }

    /// «Как на фото»: огромный день недели вразрядку, под ним дата и время
    fn hero(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Stack(vec![
            line(&t.day, self.big_face("Michroma", "Unbounded"), px(0.092), 400, 0.42, 0),
            line(&t.date_full, self.small_face(), px(0.031), 600, 0.08, px(0.04)),
            line(
                &format!("- {} -", self.time_ampm()),
                self.small_face(),
                px(0.022),
                400,
                0.14,
                px(0.024),
            ),
        ])
    }

    /// Крупное время и подпись с датой
    fn minimal(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        let sub = if t.ampm.is_empty() {
            format!("{}, {}", t.day, t.date_short)
        } else {
            format!("{} · {}, {}", t.ampm, t.day, t.date_short)
        };
        Layout::Stack(vec![
            line(&t.time, self.big_face("Jura", "Jura"), px(0.19), 400, 0.0, 0),
            line(&sub, self.small_face(), px(0.026), 300, 0.28, px(0.04)),
        ])
    }

    /// Время | день недели и дата
    fn split(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        let date = if t.ampm.is_empty() {
            t.date_full.clone()
        } else {
            format!("{} · {}", t.date_full, t.ampm)
        };
        Layout::Split {
            left: vec![line(&t.time, self.big_face("Unbounded", "Unbounded"), px(0.12), 400, 0.0, 0)],
            right: vec![
                line(&t.day, self.small_face(), px(0.036), 600, 0.18, 0),
                line(&date, self.small_face(), px(0.026), 300, 0.12, px(0.022)),
            ],
            bar_w: px(0.004).max(2),
            gap: px(0.035),
            top: false,
        }
    }

    /// Часы над минутами
    fn vertical(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        let face = self.big_face("Michroma", "Unbounded");
        let mut v = vec![
            line(&t.hh, face.clone(), px(0.2), 400, 0.06, 0),
            line(&t.mm, face.clone(), px(0.2), 400, 0.06, px(0.05)),
        ];
        if self.cfg.seconds {
            v.push(line(&t.ss, face, px(0.2), 400, 0.06, px(0.05)));
        }
        let ampm = if t.ampm.is_empty() {
            String::new()
        } else {
            format!(" · {}", t.ampm)
        };
        let sub = format!("{} · {}{}", t.day_short, t.date_short, ampm);
        v.push(line(&sub, self.small_face(), px(0.024), 400, 0.3, px(0.06)));
        Layout::Stack(v)
    }

    /// Время словами: «ДВАДЦАТЬ МИНУТ / ВТОРОГО»
    fn words(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        let (top, big) = words(self.en, self.st);
        let sub = format!("{} · {}, {}", self.time_ampm(), t.day, t.date_short);
        Layout::Stack(vec![
            line(&top, self.small_face(), px(0.04), 300, 0.24, 0),
            line(&big, self.big_face("Michroma", "Unbounded"), px(0.1), 400, 0.12, px(0.032)),
            line(&sub, self.small_face(), px(0.021), 400, 0.22, px(0.045)),
        ])
    }

    /// Календарь: огромное число, рядом месяц, день недели и время
    fn calendar(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Split {
            left: vec![line(&t.dnum, self.big_face("Unbounded", "Unbounded"), px(0.21), 400, 0.0, 0)],
            right: vec![
                line(&t.month, self.small_face(), px(0.05), 600, 0.12, 0),
                line(&t.day, self.small_face(), px(0.03), 300, 0.24, px(0.03)),
                line(&self.time_ampm(), self.small_face(), px(0.03), 400, 0.16, px(0.022)),
            ],
            bar_w: px(0.004).max(2),
            gap: px(0.035),
            top: false,
        }
    }

    /// Контур: большое время полыми буквами
    fn outline(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        let mut time = line(&self.time_ampm(), self.big_face("Michroma", "Michroma"), px(0.19), 400, 0.04, 0);
        time.outline = true;
        Layout::Stack(vec![
            time,
            line(
                &format!("{}, {}", t.day, t.date_short),
                self.small_face(),
                px(0.026),
                400,
                0.3,
                px(0.05),
            ),
        ])
    }

    /// Постер: очень крупные узкие жирные цифры
    fn poster(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        let face = if is_auto(&self.cfg.font) {
            "Bahnschrift Condensed".into()
        } else {
            self.cfg.font.clone()
        };
        let date = if t.ampm.is_empty() {
            t.date_full.clone()
        } else {
            format!("{} · {}", t.ampm, t.date_full)
        };
        Layout::Stack(vec![
            line(&t.day, self.small_face(), px(0.03), 600, 0.5, 0),
            line(&t.time, face, px(0.32), 700, 0.0, px(0.04)),
            line(&date, self.small_face(), px(0.028), 300, 0.36, px(0.045)),
        ])
    }

    /// Одной строкой — компактно
    fn one_line(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Split {
            left: vec![line(
                &self.time_ampm(),
                self.big_face("Unbounded", "Unbounded"),
                px(0.05),
                400,
                0.0,
                0,
            )],
            right: vec![line(
                &format!("{}, {}", t.day, t.date_full),
                self.small_face(),
                px(0.024),
                400,
                0.16,
                0,
            )],
            bar_w: px(0.003).max(2),
            gap: px(0.022),
            top: false,
        }
    }

    /// Техно: цифры вразрядку (Michroma годится и для русского — в цифрах кириллица не нужна)
    fn techno(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Stack(vec![
            line(&t.day, self.small_face(), px(0.024), 400, 0.6, 0),
            line(
                &self.time_ampm(),
                self.big_face("Michroma", "Michroma"),
                px(0.11),
                400,
                0.38,
                px(0.04),
            ),
            line(&t.date_full, self.small_face(), px(0.024), 300, 0.3, px(0.04)),
        ])
    }

    /// Пиксельное табло: время и подпись светящимися точками (свой шрифт Hora Pixel).
    /// Шрифт здесь — часть самого стиля: выбор «Шрифт времени/подписей» в «Оформлении» не действует
    /// (иначе при выбранном, скажем, Michroma «пиксельный» стиль рисовался бы вовсе не пикселями)
    fn pixel(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Stack(vec![
            line(&self.time_ampm(), "Hora Pixel".into(), px(0.17), 400, 0.0, 0),
            line(
                &format!("{} · {}", t.day_short, t.date_short),
                "Hora Pixel".into(),
                px(0.04),
                400,
                0.1,
                px(0.05),
            ),
        ])
    }

    /// Блочный пиксель: крупные квадратные пиксели, как в играх-песочницах (свой шрифт Hora Block)
    fn block(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Stack(vec![
            line(&t.day, "Hora Block".into(), px(0.036), 400, 0.12, 0),
            line(&self.time_ampm(), "Hora Block".into(), px(0.18), 400, 0.0, px(0.035)),
            line(&t.date_short, "Hora Block".into(), px(0.03), 400, 0.12, px(0.045)),
        ])
    }

    /// Стрелочные часы
    fn analog(&self) -> Layout {
        let (t, px) = (&self.t, |f: f32| self.px(f));
        Layout::Dial {
            r: px(0.17),
            gap: px(0.05),
            lines: vec![
                line(&t.day, self.small_face(), px(0.03), 600, 0.3, 0),
                line(&t.date_short, self.small_face(), px(0.022), 300, 0.28, px(0.022)),
            ],
        }
    }

    /// «Точно как на фото»: день недели своим шрифтом с разрывами в буквах (русский или английский)
    fn photo(&self) -> Layout {
        let (cfg, st, t) = (self.cfg, self.st, &self.t);
        let px = |f: f32| self.px(f);
        let mut h = st.wHour as u32;
        let time = if cfg.is_24h() {
            format!("{:02}:{:02}", h, st.wMinute)
        } else {
            let ampm = if h < 12 { "AM" } else { "PM" };
            h %= 12;
            if h == 0 {
                h = 12;
            }
            format!("{}:{:02} {}", h, st.wMinute, ampm)
        };
        // с секундами AM/PM в этом стиле не показывается (так было всегда): «9:41 AM» → «9:41:05»
        let time = if cfg.seconds {
            format!(
                "{}:{:02}",
                time.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' '),
                st.wSecond
            )
        } else {
            time
        };
        let face = if is_auto(&cfg.font) {
            "WallClock Split".to_string()
        } else {
            cfg.font.clone()
        };
        let mut big = line(&t.day, face.clone(), px(0.1), 400, 0.2, 0);
        // Megrim тонкий — для него утолщение и растяжение; свой шрифт уже нужной толщины
        if face == "Megrim" {
            big.font.stretch = 1.35;
            big.bold = 0.032;
            big.spacing = (big.font.px as f32 * 0.17) as i32;
        }
        Layout::Stack(vec![
            big,
            line(&t.date_full, self.small_face(), px(0.029), 400, 0.03, px(0.04)),
            line(&format!("- {} -", time), self.small_face(), px(0.018), 400, 0.06, px(0.024)),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::super::time::at;
    use super::*;
    use crate::config::TimeFormat;

    /// Все стили — прямо из перечисления: новый стиль попадёт в проверки сам.
    const STYLES: &[Style] = Style::ALL;

    fn cfg(style: Style, lang: Lang) -> Config {
        Config {
            style,
            lang,
            time_format: TimeFormat::H24,
            seconds: false,
            blink_colon: false,
            font: "auto".into(),
            font2: "auto".into(),
            ..Config::default()
        }
    }

    fn make(c: &Config) -> Layout {
        build(c, &at("2026-03-07T09:41:05"), 1080.0)
    }

    fn txt(l: &Line) -> String {
        String::from_utf16_lossy(&l.text)
    }

    fn texts_of(l: &Layout) -> Vec<String> {
        l.lines().into_iter().map(txt).collect()
    }

    #[test]
    fn every_style_has_its_shape() {
        for &style in STYLES {
            let layout = make(&cfg(style, Lang::Ru));
            let shape = match (&layout, style) {
                (Layout::Split { left, right, top, .. }, Style::Split | Style::Calendar | Style::Line) => {
                    !left.is_empty() && !right.is_empty() && !top
                }
                (Layout::Dial { r, lines, .. }, Style::Analog) => *r > 0 && lines.len() == 2,
                (Layout::Stack(v), s) => !matches!(s, Style::Split | Style::Calendar | Style::Line | Style::Analog) && v.len() >= 2,
                _ => false,
            };
            assert!(shape, "стиль {style}: не та раскладка");
            // в каждой строке есть текст и шрифт
            for l in layout.lines() {
                assert!(!l.text.is_empty() && !l.font.face.is_empty() && l.font.px >= 6, "стиль {style}");
            }
        }
        // неизвестное слово стиля в файле настроек рисуется как «hero»
        assert_eq!(Style::default(), Style::Hero);
    }

    #[test]
    fn hero_lines() {
        assert_eq!(
            texts_of(&make(&cfg(Style::Hero, Lang::Ru))),
            ["СУББОТА", "7 МАРТА 2026", "- 09:41 -"]
        );
        let en12 = Config {
            time_format: TimeFormat::H12,
            ..cfg(Style::Hero, Lang::En)
        };
        assert_eq!(texts_of(&make(&en12)), ["SATURDAY", "MARCH 7, 2026", "- 9:41 AM -"]);
    }

    #[test]
    fn style_texts() {
        assert_eq!(texts_of(&make(&cfg(Style::Minimal, Lang::Ru))), ["09:41", "СУББОТА, 7 МАРТА"]);
        assert_eq!(texts_of(&make(&cfg(Style::Split, Lang::Ru))), ["09:41", "СУББОТА", "7 МАРТА 2026"]);
        assert_eq!(texts_of(&make(&cfg(Style::Vertical, Lang::Ru))), ["09", "41", "СБ · 7 МАРТА"]);
        assert_eq!(
            texts_of(&make(&cfg(Style::Calendar, Lang::En))),
            ["7", "MARCH", "SATURDAY", "09:41"]
        );
        assert_eq!(texts_of(&make(&cfg(Style::Line, Lang::Ru))), ["09:41", "СУББОТА, 7 МАРТА 2026"]);
        assert_eq!(texts_of(&make(&cfg(Style::Pixel, Lang::Ru))), ["09:41", "СБ · 7 МАРТА"]);
        assert_eq!(texts_of(&make(&cfg(Style::Block, Lang::En))), ["SATURDAY", "09:41", "MARCH 7"]);
        assert_eq!(texts_of(&make(&cfg(Style::Analog, Lang::Ru))), ["СУББОТА", "7 МАРТА"]);
        assert_eq!(
            texts_of(&make(&cfg(Style::Words, Lang::Ru))),
            ["БЕЗ ДВАДЦАТИ", "ДЕСЯТЬ", "09:41 · СУББОТА, 7 МАРТА"]
        );
        assert_eq!(
            texts_of(&make(&cfg(Style::Photo, Lang::En))),
            ["SATURDAY", "MARCH 7, 2026", "- 09:41 -"]
        );
    }

    // в 12-часовом формате AM/PM попадает в подпись, а не теряется
    #[test]
    fn am_pm_is_shown() {
        for &style in STYLES {
            if style == Style::Analog {
                continue; // стрелкам AM/PM не нужен
            }
            let c = Config {
                time_format: TimeFormat::H12,
                ..cfg(style, Lang::En)
            };
            let all = texts_of(&build(&c, &at("2026-03-07T21:05:00"), 1080.0)).join(" | ");
            assert!(all.contains("PM"), "стиль {style}: {all}");
        }
    }

    #[test]
    fn seconds_add_a_line_or_digits() {
        let c = Config {
            seconds: true,
            ..cfg(Style::Vertical, Lang::Ru)
        };
        assert_eq!(texts_of(&make(&c)), ["09", "41", "05", "СБ · 7 МАРТА"]);
        let c = Config {
            seconds: true,
            ..cfg(Style::Hero, Lang::Ru)
        };
        assert_eq!(texts_of(&make(&c))[2], "- 09:41:05 -");
        let c = Config {
            seconds: true,
            ..cfg(Style::Photo, Lang::Ru)
        };
        assert_eq!(texts_of(&make(&c))[2], "- 09:41:05 -");
    }

    #[test]
    fn auto_font_depends_on_language() {
        let face = |c: &Config, i: usize| make(c).lines()[i].font.face.clone();
        // крупная строка: свой шрифт для русского и английского; подписи — Bahnschrift
        assert_eq!(face(&cfg(Style::Hero, Lang::Ru), 0), "Unbounded");
        assert_eq!(face(&cfg(Style::Hero, Lang::En), 0), "Michroma");
        assert_eq!(face(&cfg(Style::Hero, Lang::Ru), 1), "Bahnschrift");
        assert_eq!(face(&cfg(Style::Poster, Lang::Ru), 1), "Bahnschrift Condensed");
        assert_eq!(face(&cfg(Style::Photo, Lang::Ru), 0), "WallClock Split");
        // пустая строка в настройках — то же, что «авто» (в любом регистре)
        let empty = Config {
            font: String::new(),
            font2: "AUTO".into(),
            ..cfg(Style::Hero, Lang::En)
        };
        assert_eq!(
            (face(&empty, 0), face(&empty, 1)),
            ("Michroma".to_string(), "Bahnschrift".to_string())
        );
    }

    #[test]
    fn chosen_fonts_are_used() {
        let c = Config {
            font: "Jura".into(),
            font2: "Oswald".into(),
            ..cfg(Style::Hero, Lang::Ru)
        };
        let l = make(&c);
        let faces: Vec<&str> = l.lines().iter().map(|l| l.font.face.as_str()).collect();
        assert_eq!(faces, ["Jura", "Oswald", "Oswald"]);
        let c = Config {
            font: "Russo One".into(),
            ..cfg(Style::Poster, Lang::Ru)
        };
        assert_eq!(make(&c).lines()[1].font.face, "Russo One");
    }

    // пиксельные стили рисуются только своим шрифтом — выбор в настройках на них не действует
    #[test]
    fn pixel_styles_ignore_font_choice() {
        for (style, face) in [(Style::Pixel, "Hora Pixel"), (Style::Block, "Hora Block")] {
            let c = Config {
                font: "Michroma".into(),
                font2: "Jura".into(),
                ..cfg(style, Lang::Ru)
            };
            assert!(make(&c).lines().iter().all(|l| l.font.face == face), "стиль {style}");
        }
    }

    #[test]
    fn sizes_follow_scale() {
        let st = at("2026-03-07T09:41:05");
        let c = cfg(Style::Hero, Lang::Ru);
        let px = |k: f32, i: usize| build(&c, &st, k).lines()[i].font.px;
        assert_eq!((px(1080.0, 0), px(1080.0, 1), px(1080.0, 2)), (99, 33, 24));
        assert_eq!(px(2160.0, 0), 199);
        // разрядка — доля размера шрифта, отступ строки — доля единицы размера
        let l = build(&c, &st, 1080.0);
        assert_eq!((l.lines()[0].spacing, l.lines()[1].gap), (42, 43));
        // совсем мелко не бывает: шрифт не меньше 6 точек
        assert!(build(&c, &st, 10.0).lines().iter().all(|l| l.font.px == 6));
    }

    #[test]
    fn special_lines() {
        // «контур»: полым рисуется только время
        let outline: Vec<bool> = make(&cfg(Style::Outline, Lang::Ru)).lines().iter().map(|l| l.outline).collect();
        assert_eq!(outline, [true, false]);
        // «фото» с тонким Megrim: буквы шире и жирнее; со своим шрифтом — как есть
        let megrim = Config {
            font: "Megrim".into(),
            ..cfg(Style::Photo, Lang::Ru)
        };
        let l = make(&megrim);
        assert!(l.lines()[0].font.stretch > 1.3 && l.lines()[0].bold > 0.0);
        let own = make(&cfg(Style::Photo, Lang::Ru));
        assert!(own.lines()[0].font.stretch == 1.0 && own.lines()[0].bold == 0.0);
    }

    #[test]
    fn layout_lines_order() {
        // у «слева | справа» сначала идут левые строки, потом правые
        let l = make(&cfg(Style::Calendar, Lang::Ru));
        let Layout::Split { left, right, .. } = &l else {
            panic!("календарь — раскладка «слева | справа»")
        };
        assert_eq!((left.len(), right.len(), l.lines().len()), (1, 3, 4));
        assert_eq!(txt(l.lines()[0]), "7");
        assert!(is_auto("") && is_auto("auto") && is_auto("Auto") && !is_auto("Jura"));
    }
}
