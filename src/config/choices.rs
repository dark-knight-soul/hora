// Настройки «один вариант из нескольких»: откуда брать обои, стиль часов, положение на экране и т. п.
//
// В config.ini у каждого варианта своё слово (style = pixel). Здесь — единственное место, где эти слова
// записаны: остальная программа сравнивает варианты перечислений, и опечатку в них ловит компилятор.
// Слова менять нельзя — это формат файла настроек, его читают и старые версии программы.
use std::fmt;
use std::str::FromStr;

/// Перечисление настройки вместе со словами для config.ini.
///
/// `choice!(Имя, unknown => Вариант { Вариант = "слово", … })` даёт:
///   * `Имя::ALL` — все варианты по порядку;
///   * `as_str()` и вывод через `{}` — слово для файла;
///   * разбор из строки (`"pixel".parse::<Style>()`) — только точное слово, регистр важен;
///   * `Default` — вариант после `unknown =>`: так программа понимает слово, которого не знает
///     (config.ini правят руками, и опечатка не должна ничего ломать). Это не обязательно то же самое,
///     что значение настройки в свежей установке, — те записаны в `Config::default()`.
macro_rules! choice {
    ($(#[$meta:meta])* $name:ident, unknown => $fallback:ident { $($(#[$vmeta:meta])* $var:ident = $word:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum $name {
            $($(#[$vmeta])* $var),+
        }

        impl $name {
            /// Все варианты — в том порядке, в каком они записаны в перечислении.
            pub const ALL: &'static [$name] = &[$($name::$var),+];

            /// Слово, которым вариант записывается в config.ini.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$var => $word),+
                }
            }
        }

        impl Default for $name {
            fn default() -> Self {
                $name::$fallback
            }
        }

        impl FromStr for $name {
            type Err = ();
            fn from_str(word: &str) -> Result<Self, ()> {
                Self::ALL.iter().copied().find(|v| v.as_str() == word).ok_or(())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

// ---------------- обои ----------------

choice! {
    /// Откуда брать обои.
    Source, unknown => Wallhaven {
        Wallhaven = "wallhaven",
        Folder = "folder",
        Both = "both",
        /// только папка избранного (если она пуста — обычные источники)
        Favorites = "favorites",
    }
}

choice! {
    /// Обои на нескольких мониторах.
    WallMode, unknown => Same {
        /// одинаковые на всех
        Same = "same",
        /// свои на каждом
        PerMonitor = "per_monitor",
        /// одна картинка, растянутая на все экраны
        Span = "span",
    }
}

choice! {
    /// Порядок картинок на Wallhaven.
    Sorting, unknown => Toplist {
        /// популярные за период
        Toplist = "toplist",
        Random = "random",
    }
}

choice! {
    /// Как растягивать картинку по экрану (так же называются режимы в самой Windows).
    WallFit, unknown => Fill {
        Fill = "fill",
        Fit = "fit",
        Stretch = "stretch",
        Center = "center",
        Tile = "tile",
        Span = "span",
    }
}

choice! {
    /// Анимация смены обоев. Незнакомое слово — «без анимации»: так было всегда, хотя в свежей
    /// установке стоит растворение.
    WallAnim, unknown => None {
        None = "none",
        Fade = "fade",
        Slide = "slide",
        Wipe = "wipe",
        Circle = "circle",
        Blinds = "blinds",
        /// каждый раз случайная из остальных
        Random = "random",
    }
}

// ---------------- часы и погода ----------------

choice! {
    /// На каком мониторе показывать (часы и виджет погоды выбирают это каждый для себя).
    MonitorChoice, unknown => Primary {
        Primary = "primary",
        Second = "second",
        All = "all",
    }
}

choice! {
    /// Стиль часов. Порядок — как в меню.
    Style, unknown => Hero {
        Hero = "hero",
        Photo = "photo",
        Minimal = "minimal",
        Pixel = "pixel",
        Block = "block",
        Split = "split",
        Vertical = "vertical",
        Words = "words",
        Calendar = "calendar",
        Outline = "outline",
        Poster = "poster",
        Line = "line",
        Techno = "techno",
        Analog = "analog",
    }
}

impl Style {
    /// Пиксельные стили всегда рисуются своими шрифтами: только у них бывает мигающее двоеточие.
    pub fn is_pixel_font(self) -> bool {
        matches!(self, Style::Pixel | Style::Block)
    }
}

choice! {
    /// Язык надписей на часах и в погоде. Всё, что не английский, — русский (так было и со словами);
    /// в свежей установке язык берётся из Windows — см. `Config::default()`.
    Lang, unknown => Ru {
        Ru = "ru",
        En = "en",
    }
}

choice! {
    /// Формат времени: авто — по языку часов (по-английски 12 часов, иначе 24).
    TimeFormat, unknown => Auto {
        Auto = "auto",
        H24 = "24",
        H12 = "12",
    }
}

choice! {
    /// Подложка «матовое стекло» под часами и погодой.
    Backdrop, unknown => Off {
        Off = "off",
        On = "on",
        /// только на пёстром фоне
        Auto = "auto",
    }
}

choice! {
    /// Место на экране (и часов, и виджета погоды).
    Position, unknown => Center {
        Center = "center",
        Top = "top",
        Bottom = "bottom",
        Left = "left",
        Right = "right",
        TopLeft = "top-left",
        TopRight = "top-right",
        BottomLeft = "bottom-left",
        BottomRight = "bottom-right",
    }
}

/// Место по одной оси экрана: у начала (слева / сверху), посередине или у конца (справа / снизу).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Start,
    Middle,
    End,
}

impl Position {
    /// Положение по горизонтали и по вертикали.
    pub fn edges(self) -> (Edge, Edge) {
        use Edge::*;
        match self {
            Position::Center => (Middle, Middle),
            Position::Top => (Middle, Start),
            Position::Bottom => (Middle, End),
            Position::Left => (Start, Middle),
            Position::Right => (End, Middle),
            Position::TopLeft => (Start, Start),
            Position::TopRight => (End, Start),
            Position::BottomLeft => (Start, End),
            Position::BottomRight => (End, End),
        }
    }

    /// Положение из слова в config.ini. Раньше положение хранилось как текст, и расстановка искала в нём
    /// «left» / «right» где угодно и «top» / «bottom» в начале. Поэтому слова с опечаткой («topleft»,
    /// «top_right») тоже работали — и должны работать дальше; совсем незнакомое слово — «по центру».
    pub fn from_loose_word(word: &str) -> Position {
        if let Ok(p) = word.parse() {
            return p;
        }
        let x = if word.contains(Position::Left.as_str()) {
            Edge::Start
        } else if word.contains(Position::Right.as_str()) {
            Edge::End
        } else {
            Edge::Middle
        };
        let y = if word.starts_with(Position::Top.as_str()) {
            Edge::Start
        } else if word.starts_with(Position::Bottom.as_str()) {
            Edge::End
        } else {
            Edge::Middle
        };
        // девять вариантов — это все сочетания трёх мест по каждой оси, так что подходящий есть всегда
        Position::ALL.iter().copied().find(|p| p.edges() == (x, y)).unwrap_or_default()
    }
}

// ---------------- окно настроек и меню ----------------

choice! {
    /// Тема окна настроек: авто — как у приложений Windows.
    UiTheme, unknown => Auto {
        Auto = "auto",
        Light = "light",
        Dark = "dark",
    }
}

choice! {
    /// Язык окна и меню: авто — как в Windows.
    UiLang, unknown => Auto {
        Auto = "auto",
        Ru = "ru",
        En = "en",
    }
}

// ---------------- живые обои ----------------
//
// Это то, что выбрал пользователь. У процесса живых обоев свои перечисления — `live::Mode` и `live::Effect`:
// там уже итог («по погоде» превращён в конкретный эффект или в «ничего», у видео есть путь к файлу).
// Превращение выбора в итог — в одном месте, app/video.rs.

choice! {
    /// Живые обои: выключены, эффекты поверх обоев или видео вместо картинки.
    LiveMode, unknown => Off {
        Off = "off",
        Effects = "effects",
        Video = "video",
    }
}

choice! {
    /// Эффект живых обоев.
    LiveEffect, unknown => Snow {
        Snow = "snow",
        Rain = "rain",
        Stars = "stars",
        Leaves = "leaves",
        Fireflies = "fireflies",
        /// по погоде за окном: снег, дождь, звёзды или ничего
        Weather = "weather",
    }
}

choice! {
    /// Откуда брать видео.
    VideoSource, unknown => Both {
        Both = "both",
        /// только своя папка
        Folder = "folder",
        /// только обои Wallpaper Engine
        We = "we",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Слова одного перечисления: каждое читается обратно в свой вариант, повторов нет,
    /// а регистр и лишние пробелы — уже не то же слово (их убирает разбор файла, не перечисление).
    fn check<T>(name: &str, all: &[T], unknown: T)
    where
        T: Copy + PartialEq + fmt::Debug + fmt::Display + FromStr + Default,
    {
        assert!(!all.is_empty(), "{name}: пусто");
        for (i, v) in all.iter().enumerate() {
            let word = v.to_string();
            assert!(!word.is_empty(), "{name}: пустое слово у {v:?}");
            assert_eq!(word, word.to_lowercase(), "{name}: слова в файле — строчными, иначе не прочитаются");
            assert!(
                !word.contains(' ') && !word.contains(';'),
                "{name}: «{word}» не переживёт разбор строки файла"
            );
            assert_eq!(word.parse::<T>().ok(), Some(*v), "{name}: «{word}» не читается обратно");
            assert!(
                !all[..i].iter().any(|o| o.to_string() == word),
                "{name}: слово «{word}» повторяется"
            );
            assert!(
                word.to_uppercase().parse::<T>().is_err() || word == word.to_uppercase(),
                "{name}: регистр важен"
            );
            assert!(format!(" {word}").parse::<T>().is_err(), "{name}: пробел — не часть слова");
        }
        for bad in ["", "?", "нет такого", "auto2", "none ", "0", "1"] {
            assert!(bad.parse::<T>().is_err(), "{name}: «{bad}» не должно читаться");
        }
        assert_eq!(T::default(), unknown, "{name}: вариант для незнакомого слова");
        assert!(all.contains(&unknown));
    }

    #[test]
    fn every_word_reads_back() {
        check("Source", Source::ALL, Source::Wallhaven);
        check("WallMode", WallMode::ALL, WallMode::Same);
        check("Sorting", Sorting::ALL, Sorting::Toplist);
        check("WallFit", WallFit::ALL, WallFit::Fill);
        check("WallAnim", WallAnim::ALL, WallAnim::None);
        check("MonitorChoice", MonitorChoice::ALL, MonitorChoice::Primary);
        check("Style", Style::ALL, Style::Hero);
        check("Lang", Lang::ALL, Lang::Ru);
        check("TimeFormat", TimeFormat::ALL, TimeFormat::Auto);
        check("Backdrop", Backdrop::ALL, Backdrop::Off);
        check("Position", Position::ALL, Position::Center);
        check("UiTheme", UiTheme::ALL, UiTheme::Auto);
        check("UiLang", UiLang::ALL, UiLang::Auto);
        check("LiveMode", LiveMode::ALL, LiveMode::Off);
        check("LiveEffect", LiveEffect::ALL, LiveEffect::Snow);
        check("VideoSource", VideoSource::ALL, VideoSource::Both);
    }

    // Слова — формат config.ini: их читают и прошлые версии программы, поэтому они записаны здесь ещё раз.
    // Тест падает, если слово поменяли, убрали или переставили варианты (порядок виден в меню).
    #[test]
    fn words_are_the_file_format() {
        fn words<T: fmt::Display>(all: &[T]) -> String {
            all.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ")
        }
        assert_eq!(words(Source::ALL), "wallhaven folder both favorites");
        assert_eq!(words(WallMode::ALL), "same per_monitor span");
        assert_eq!(words(Sorting::ALL), "toplist random");
        assert_eq!(words(WallFit::ALL), "fill fit stretch center tile span");
        assert_eq!(words(WallAnim::ALL), "none fade slide wipe circle blinds random");
        assert_eq!(words(MonitorChoice::ALL), "primary second all");
        assert_eq!(
            words(Style::ALL),
            "hero photo minimal pixel block split vertical words calendar outline poster line techno analog"
        );
        assert_eq!(words(Lang::ALL), "ru en");
        assert_eq!(words(TimeFormat::ALL), "auto 24 12");
        assert_eq!(words(Backdrop::ALL), "off on auto");
        assert_eq!(
            words(Position::ALL),
            "center top bottom left right top-left top-right bottom-left bottom-right"
        );
        assert_eq!(words(UiTheme::ALL), "auto light dark");
        assert_eq!(words(UiLang::ALL), "auto ru en");
        assert_eq!(words(LiveMode::ALL), "off effects video");
        assert_eq!(words(LiveEffect::ALL), "snow rain stars leaves fireflies weather");
        assert_eq!(words(VideoSource::ALL), "both folder we");
    }

    #[test]
    fn positions_cover_the_whole_grid() {
        // девять положений — девять разных сочетаний «по горизонтали × по вертикали»
        let mut seen = Vec::new();
        for p in Position::ALL {
            assert!(!seen.contains(&p.edges()), "{p}: такое место уже есть");
            seen.push(p.edges());
        }
        assert_eq!(seen.len(), 9);
        // точное слово читается само в себя
        for p in Position::ALL {
            assert_eq!(Position::from_loose_word(p.as_str()), *p);
        }
    }

    #[test]
    fn loose_position_words_work_as_before() {
        use Position::*;
        // «left» / «right» — где угодно в слове, «top» / «bottom» — только в начале
        let cases = [
            ("topleft", TopLeft),
            ("top_right", TopRight),
            ("top right", TopRight),
            ("bottomleft", BottomLeft),
            ("bottom.right", BottomRight),
            ("topmost", Top),
            ("bottom-center", Bottom),
            ("leftish", Left),
            ("upright", Right),
            // вертикаль не в начале слова — не считается
            ("left-top", Left),
            ("right-bottom", Right),
            ("center-top", Center),
            // «left» проверяется раньше «right»
            ("top-left-right", TopLeft),
            // совсем незнакомое — по центру
            ("", Center),
            ("middle", Center),
            ("nowhere", Center),
            ("сверху", Center),
        ];
        for (word, want) in cases {
            assert_eq!(Position::from_loose_word(word), want, "«{word}»");
        }
    }

    #[test]
    fn pixel_styles() {
        for s in Style::ALL {
            assert_eq!(s.is_pixel_font(), matches!(s, Style::Pixel | Style::Block), "{s}");
        }
    }
}
