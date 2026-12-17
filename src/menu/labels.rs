// Списки вариантов с подписями: (значение настройки, подпись в меню и в окне настроек).
// Команды меню для них — в ids.rs. У каждой русской подписи должен быть перевод в i18n.rs —
// это проверяют тесты в i18n.rs.
//
// Значения «один вариант из нескольких» — сами варианты перечислений из config (слова для config.ini
// записаны там же, у перечислений). Длина такого списка задана числом вариантов перечисления: добавили
// вариант, а в список забыли — программа не соберётся. Что каждый вариант в списке ровно один раз,
// проверяет тест внизу файла.
use crate::config::{
    Backdrop, Lang, LiveEffect, LiveMode, MonitorChoice, Position, Source, Style, UiLang, UiTheme, VideoSource, WallAnim, WallMode,
};

// обои: как часто менять, откуда брать, как часто подмешивать избранное
pub(crate) const INTERVALS: [(u32, &str); 8] = [
    (0, "Только вручную"),
    (5, "5 минут"),
    (15, "15 минут"),
    (30, "30 минут"),
    (60, "1 час"),
    (180, "3 часа"),
    (720, "12 часов"),
    (1440, "1 день"),
];
pub(crate) const SOURCES: [(Source, &str); Source::ALL.len()] = [
    (Source::Wallhaven, "Wallhaven (интернет)"),
    (Source::Folder, "Моя папка"),
    (Source::Both, "Wallhaven + моя папка"),
    (Source::Favorites, "Только избранное"),
];
pub(crate) const FAV_MIXES: [(u32, &str); 3] = [(0, "Нет"), (20, "Иногда"), (50, "Часто")];

// обои на нескольких мониторах и анимация смены
pub(crate) const WALL_MODES: [(WallMode, &str); WallMode::ALL.len()] = [
    (WallMode::Same, "Одинаковые"),
    (WallMode::PerMonitor, "Разные на каждом"),
    (WallMode::Span, "Единые (одна картинка на все экраны)"),
];
pub(crate) const ANIMS: [(WallAnim, &str); WallAnim::ALL.len()] = [
    (WallAnim::None, "Без анимации"),
    (WallAnim::Fade, "Растворение"),
    (WallAnim::Slide, "Сдвиг"),
    (WallAnim::Wipe, "Шторка"),
    (WallAnim::Circle, "Круг из центра"),
    (WallAnim::Blinds, "Жалюзи"),
    (WallAnim::Random, "Случайная"),
];
pub(crate) const ANIM_SPEEDS: [(u32, &str); 3] = [(450, "Быстро"), (900, "Обычно"), (1600, "Медленно")];

// живые обои
pub(crate) const LIVE_MODES: [(LiveMode, &str); LiveMode::ALL.len()] = [
    (LiveMode::Off, "Выключены"),
    (LiveMode::Effects, "Эффекты поверх обоев"),
    (LiveMode::Video, "Видео"),
];
pub(crate) const LIVE_EFFECTS: [(LiveEffect, &str); LiveEffect::ALL.len()] = [
    (LiveEffect::Snow, "Снег"),
    (LiveEffect::Rain, "Дождь"),
    (LiveEffect::Stars, "Звёзды"),
    (LiveEffect::Leaves, "Листопад"),
    (LiveEffect::Fireflies, "Светлячки"),
    (LiveEffect::Weather, "По погоде"),
];
pub(crate) const LIVE_DENSITY: [(u32, &str); 3] = [(1, "Мало"), (2, "Средне"), (3, "Много")];
pub(crate) const VIDEO_SOURCES: [(VideoSource, &str); VideoSource::ALL.len()] = [
    (VideoSource::Both, "Всё"),
    (VideoSource::Folder, "Моя папка"),
    (VideoSource::We, "Wallpaper Engine"),
];

// часы
pub(crate) const CLOCK_MONS: [(MonitorChoice, &str); MonitorChoice::ALL.len()] = [
    (MonitorChoice::Primary, "Основной"),
    (MonitorChoice::Second, "Второй"),
    (MonitorChoice::All, "На всех"),
];
pub(crate) const BACKDROPS: [(Backdrop, &str); Backdrop::ALL.len()] = [
    (Backdrop::Off, "Нет"),
    (Backdrop::On, "Всегда"),
    (Backdrop::Auto, "Авто (только на пёстром фоне)"),
];
// Стили часов: (стиль, название). Как выглядит каждый — видно в предпросмотре окна настроек.
// Под стили отведены номера с 210 по 224 (см. Command::Style в ids.rs; 225 уже занят) — больше 15 стилей сюда не влезет.
pub(crate) const STYLES: [(Style, &str); Style::ALL.len()] = [
    (Style::Hero, "День недели"),
    (Style::Photo, "Буквы с разрывами"),
    (Style::Minimal, "Крупное время"),
    (Style::Pixel, "Пиксельное табло"),
    (Style::Block, "Блочный пиксель"),
    (Style::Split, "Время | дата"),
    (Style::Vertical, "Вертикально"),
    (Style::Words, "Словами"),
    (Style::Calendar, "Календарь"),
    (Style::Outline, "Контур"),
    (Style::Poster, "Постер"),
    (Style::Line, "Одной строкой"),
    (Style::Techno, "Техно"),
    (Style::Analog, "Стрелки"),
];
pub(crate) const LANGS: [(Lang, &str); Lang::ALL.len()] = [(Lang::Ru, "Русский"), (Lang::En, "English")];
pub(crate) const POSITIONS: [(Position, &str); Position::ALL.len()] = [
    (Position::Center, "По центру"),
    (Position::Top, "Сверху"),
    (Position::Bottom, "Снизу"),
    (Position::Left, "Слева"),
    (Position::Right, "Справа"),
    (Position::TopLeft, "Слева сверху"),
    (Position::TopRight, "Справа сверху"),
    (Position::BottomLeft, "Слева снизу"),
    (Position::BottomRight, "Справа снизу"),
];
pub(crate) const SCALES: [u32; 6] = [50, 75, 100, 125, 150, 200];
pub(crate) const COLORS: [(u32, &str); 14] = [
    (crate::config::COLOR_AUTO, "Авто (по яркости обоев)"),
    (0xFFFFFF, "Белый"),
    (0xFFF1DC, "Тёплый белый"),
    (0xC8CCD2, "Светло-серый"),
    (0x2B2E33, "Графит"),
    (0x0A0A0A, "Чёрный"),
    (0x8CC8FF, "Голубой"),
    (0x4F8BFF, "Синий"),
    (0x8EF0C4, "Мятный"),
    (0xC4B2FF, "Лавандовый"),
    (0xFFB0C8, "Розовый"),
    (0xF5C96A, "Золотой"),
    (0xFF9F5A, "Оранжевый"),
    (0xFF5F5F, "Красный"),
];
// Шрифты крупного текста: (имя для config.ini, подпись в меню). Пустая строка — разделитель.
pub(crate) const FONTS: [(&str, &str); 24] = [
    ("auto", "Авто (под стиль)"),
    ("", ""),
    ("Michroma", "Michroma — как на фото (только латиница)"),
    ("WallClock Split", "WallClock Split — свой, с разрывами (рус/англ)"),
    ("Megrim", "Megrim — буквы с разрывами (только латиница)"),
    ("Unbounded", "Unbounded — широкий"),
    ("Jura", "Jura — тонкий техно"),
    ("Russo One", "Russo One — жирный спортивный"),
    ("Oswald", "Oswald — узкий"),
    ("Comfortaa", "Comfortaa — округлый"),
    ("Tektur", "Tektur — угловатый"),
    ("Exo 2", "Exo 2 — футуристичный"),
    ("Montserrat Alternates Light", "Montserrat Alternates — лёгкий"),
    ("Cormorant Garamond", "Cormorant — с засечками, изящный"),
    ("Press Start 2P", "Press Start 2P — пиксельный"),
    ("Hora Pixel", "Hora Pixel — точки, как на табло (рус/англ)"),
    ("Hora Block", "Hora Block — блочные пиксели, как в играх-песочницах (рус/англ)"),
    ("", ""),
    ("Bahnschrift", "Bahnschrift (Windows)"),
    ("Bahnschrift Condensed", "Bahnschrift Condensed (Windows)"),
    ("Segoe UI Light", "Segoe UI Light (Windows)"),
    ("Segoe UI Black", "Segoe UI Black (Windows)"),
    ("Georgia", "Georgia (Windows)"),
    ("Consolas", "Consolas (Windows)"),
];
// Шрифты подписей (дата, день недели)
pub(crate) const FONTS2: [(&str, &str); 11] = [
    ("auto", "Авто (Bahnschrift)"),
    ("Segoe UI", "Segoe UI"),
    ("Segoe UI Light", "Segoe UI Light"),
    ("Jura", "Jura"),
    ("Comfortaa", "Comfortaa"),
    ("Oswald", "Oswald"),
    ("Exo 2", "Exo 2"),
    ("Montserrat Alternates Light", "Montserrat Alternates"),
    ("Tektur", "Tektur"),
    ("Georgia", "Georgia"),
    ("Consolas", "Consolas"),
];
pub(crate) const OPACITIES: [u32; 5] = [100, 85, 70, 55, 40];

// окно настроек
pub(crate) const UI_THEMES: [(UiTheme, &str); UiTheme::ALL.len()] = [
    (UiTheme::Auto, "Как в Windows"),
    (UiTheme::Light, "Светлая"),
    (UiTheme::Dark, "Тёмная"),
];
pub(crate) const UI_LANGS: [(UiLang, &str); UiLang::ALL.len()] =
    [(UiLang::Auto, "Как в Windows"), (UiLang::Ru, "Русский"), (UiLang::En, "English")];

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Debug;

    /// Каждый вариант перечисления стоит в списке ровно один раз, и в том же порядке, что в перечислении
    /// (порядок списка — это порядок пунктов меню и их номера).
    fn covers<T: Copy + PartialEq + Debug>(name: &str, list: &[(T, &str)], all: &[T]) {
        for v in all {
            let n = list.iter().filter(|(x, _)| x == v).count();
            assert_eq!(n, 1, "{name}: вариант {v:?} встречается в списке {n} раз(а), а должен один");
        }
        let order: Vec<T> = list.iter().map(|x| x.0).collect();
        assert_eq!(order, all, "{name}: порядок в списке и в перечислении разный");
    }

    // У трёх перечислений настроек списка с подписями нет, и это не забывчивость:
    //   Sorting и WallFit меняются только в config.ini (в меню и в окне таких пунктов нет);
    //   TimeFormat в меню — один выключатель «24-часовой формат» (Command::H24), а не список.
    #[test]
    fn lists_cover_their_enums() {
        covers("SOURCES", &SOURCES, Source::ALL);
        covers("WALL_MODES", &WALL_MODES, WallMode::ALL);
        covers("ANIMS", &ANIMS, WallAnim::ALL);
        covers("LIVE_MODES", &LIVE_MODES, LiveMode::ALL);
        covers("LIVE_EFFECTS", &LIVE_EFFECTS, LiveEffect::ALL);
        covers("VIDEO_SOURCES", &VIDEO_SOURCES, VideoSource::ALL);
        // один список на две настройки: монитор часов и монитор погоды
        covers("CLOCK_MONS", &CLOCK_MONS, MonitorChoice::ALL);
        covers("BACKDROPS", &BACKDROPS, Backdrop::ALL);
        covers("STYLES", &STYLES, Style::ALL);
        covers("LANGS", &LANGS, Lang::ALL);
        // и здесь один список на две настройки: место часов и место погоды
        covers("POSITIONS", &POSITIONS, Position::ALL);
        covers("UI_THEMES", &UI_THEMES, UiTheme::ALL);
        covers("UI_LANGS", &UI_LANGS, UiLang::ALL);
    }
}
