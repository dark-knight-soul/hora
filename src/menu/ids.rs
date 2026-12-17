// Команды программы: пункты меню в трее и кнопки окна настроек. Сами списки вариантов с подписями — в labels.rs.
//
// В коде команда — это значение типа `Command`. Числом она становится только на границе с Windows:
// меню трея и области нажатия окна настроек хранят номера. Номер у команды один, и записан он
// в одном месте — в таблице ниже; из неё же получаются оба перевода: `Command::id` (команда → номер)
// и `Command::from_id` (номер → команда).
//
// Команда «из списка» несёт индекс в своём списке и получает номер «первый номер + индекс». За первым
// номером должно оставаться столько свободных номеров, сколько строк в списке: если список вырос
// и налез на соседа, программа не соберётся (проверка сразу под таблицей).
use super::labels::{ANIMS, ANIM_SPEEDS, BACKDROPS, CLOCK_MONS, COLORS, FAV_MIXES, FONTS, FONTS2, INTERVALS, LANGS, LIVE_DENSITY};
use super::labels::{
    LIVE_EFFECTS, LIVE_MODES, OPACITIES, POSITIONS, SCALES, SOURCES, STYLES, UI_LANGS, UI_THEMES, VIDEO_SOURCES, WALL_MODES,
};
use crate::config::SLOTS;
use crate::wallpaper::TOPICS;

/// Сколько мониторов помещается в подменю «какой экран» (команды FavMon и BanMon).
pub(crate) const MON_MENU_MAX: usize = 10;
/// Сколько видео помещается в список выбора (команда VideoPick).
pub(crate) const VPICK_MAX: usize = 200;

// Расписание тем: у каждого времени суток SCHED_STRIDE номеров подряд — категории (с нуля) и один
// «как основные» (SCHED_SAME). Проверяется прямо при сборке: если категорий станет больше, чем номеров
// до SCHED_SAME, программа не соберётся.
const SCHED_STRIDE: usize = 50;
const SCHED_SAME: usize = 49;
const _: () = assert!(SCHED_SAME < SCHED_STRIDE && TOPICS.len() <= SCHED_SAME);

/// Одна строка — одна команда: `Имя = номер;` или, для команды из списка, `Имя(usize) = первый номер, длина списка;`.
/// Из таблицы получаются перечисление `Command`, оба перевода «команда ↔ номер» и список занятых
/// номеров `Command::RANGES` — поэтому забыть команду в одном из переводов нельзя.
macro_rules! commands {
    // Разбор таблицы по строке: команды без данных копятся в первом списке, команды из списка — во втором.
    (@row [$($unit:tt)*] [$($list:tt)*] $(#[$doc:meta])* $name:ident = $id:literal; $($rest:tt)*) => {
        commands!(@row [$($unit)* ($(#[$doc])* $name $id)] [$($list)*] $($rest)*);
    };
    (@row [$($unit:tt)*] [$($list:tt)*] $(#[$doc:meta])* $name:ident(usize) = $base:literal, $len:expr; $($rest:tt)*) => {
        commands!(@row [$($unit)*] [$($list)* ($(#[$doc])* $name $base, $len)] $($rest)*);
    };
    // Строки кончились — пишем всё разом.
    (@row
        [$(($(#[$udoc:meta])* $unit:ident $uid:literal))*]
        [$(($(#[$ldoc:meta])* $list:ident $lbase:literal, $llen:expr))*]
    ) => {
        /// Команда программы. Индекс у команд из списка всегда меньше длины списка: `from_id` других
        /// не выдаёт, а в коде индексы берутся перебором того же списка.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Command {
            $($(#[$udoc])* $unit,)*
            $($(#[$ldoc])* $list(usize),)*
        }

        impl Command {
            /// Все занятые номера: (имя команды, первый номер, сколько номеров подряд).
            pub(crate) const RANGES: &'static [(&'static str, usize, usize)] = &[
                $((stringify!($unit), $uid, 1),)*
                $((stringify!($list), $lbase, $llen),)*
            ];

            /// Номер команды для Windows (пункт меню) и для области нажатия в окне настроек.
            pub(crate) const fn id(self) -> usize {
                match self {
                    $(Command::$unit => $uid,)*
                    $(Command::$list(i) => $lbase + i,)*
                }
            }

            /// Команда по номеру. None — такого номера нет (в том числе 0 — «ничего не выбрано»).
            pub(crate) fn from_id(id: usize) -> Option<Command> {
                $(if id == $uid {
                    return Some(Command::$unit);
                })*
                $(if ($lbase..$lbase + $llen).contains(&id) {
                    return Some(Command::$list(id - $lbase));
                })*
                None
            }
        }
    };
    ($($rows:tt)*) => {
        commands!(@row [] [] $($rows)*);
    };
}

commands! {
    // ---- обои ----
    /// Следующие обои.
    Next = 100;
    /// Пауза автосмены.
    Pause = 101;
    /// Сохранить текущие обои в папку пользователя.
    Save = 102;
    /// В избранное / убрать из избранного (все экраны).
    Fav = 103;
    /// Больше не показывать (все экраны).
    Ban = 104;
    /// Открыть папку избранного.
    FavDir = 105;
    /// Открыть чёрный список.
    BanOpen = 106;
    /// Вернуть последние скрытые.
    BanUndo = 107;
    /// Как часто менять обои: индекс в INTERVALS.
    Interval(usize) = 110, INTERVALS.len();
    /// Откуда брать обои: индекс в SOURCES.
    Source(usize) = 130, SOURCES.len();
    /// Как часто показывать избранное: индекс в FAV_MIXES.
    FavMix(usize) = 800, FAV_MIXES.len();
    /// В избранное обои одного монитора: его номер.
    FavMon(usize) = 1100, MON_MENU_MAX;
    /// Больше не показывать обои одного монитора: его номер.
    BanMon(usize) = 1120, MON_MENU_MAX;

    // ---- категории и расписание тем ----
    /// Любые категории (снять все отметки и свой запрос).
    TopicAny = 559;
    /// Отметить / снять категорию: индекс в wallpaper::TOPICS.
    Topic(usize) = 560, TOPICS.len();
    /// Расписание тем вкл/выкл.
    SchedOn = 820;
    /// Категория для времени суток. Данные собирает `Command::sched` и разбирает `sched_parts`.
    Sched(usize) = 1400, SLOTS.len() * SCHED_STRIDE;

    // ---- обои на мониторах и анимация смены ----
    /// Обои на нескольких мониторах: индекс в WALL_MODES.
    WallMode(usize) = 600, WALL_MODES.len();
    /// Анимация смены: индекс в ANIMS.
    Anim(usize) = 630, ANIMS.len();
    /// Скорость анимации: индекс в ANIM_SPEEDS.
    AnimSpeed(usize) = 650, ANIM_SPEEDS.len();

    // ---- живые обои ----
    /// Режим живых обоев: индекс в LIVE_MODES.
    Live(usize) = 920, LIVE_MODES.len();
    /// Эффект поверх обоев: индекс в LIVE_EFFECTS.
    LiveEffect(usize) = 925, LIVE_EFFECTS.len();
    /// Плотность эффекта: индекс в LIVE_DENSITY.
    LiveDensity(usize) = 932, LIVE_DENSITY.len();
    /// Останавливать живые обои при работе от батареи вкл/выкл.
    LiveBattery = 936;
    /// Где искать видео: индекс в VIDEO_SOURCES.
    VideoSource(usize) = 937, VIDEO_SOURCES.len();
    /// Менять видео по таймеру вкл/выкл.
    VideoRotate = 940;
    /// Открыть папку с видео.
    VideoDir = 941;
    /// Следующее видео.
    VideoNext = 942;
    /// Выбрать видео: его номер в списке найденных.
    VideoPick(usize) = 1200, VPICK_MAX;

    // ---- часы ----
    /// Показывать часы вкл/выкл.
    ClockOn = 200;
    /// Стиль часов: индекс в STYLES (после стилей — отдельные номера с 225, больше 15 стилей не влезет).
    Style(usize) = 210, STYLES.len();
    /// Секунды вкл/выкл.
    Seconds = 225;
    /// 24-часовой формат вкл/выкл.
    H24 = 226;
    /// Тень под текстом вкл/выкл.
    Shadow = 227;
    /// «Пиксельное табло»: свечение точек вкл/выкл.
    Glow = 228;
    /// Мигающее двоеточие (пиксельные стили) вкл/выкл.
    Blink = 229;
    /// Язык часов: индекс в LANGS.
    Lang(usize) = 230, LANGS.len();
    /// Положение часов: индекс в POSITIONS.
    Pos(usize) = 240, POSITIONS.len();
    /// Размер часов: индекс в SCALES.
    Scale(usize) = 260, SCALES.len();
    /// Цвет часов: индекс в COLORS.
    Color(usize) = 400, COLORS.len();
    /// Шрифт времени: индекс в FONTS (пустая строка списка — разделитель, такая команда ничего не делает).
    Font(usize) = 440, FONTS.len();
    /// Шрифт подписей: индекс в FONTS2.
    Font2(usize) = 480, FONTS2.len();
    /// Непрозрачность часов: индекс в OPACITIES.
    Opacity(usize) = 520, OPACITIES.len();
    /// На каком мониторе часы: индекс в CLOCK_MONS.
    ClockMon(usize) = 610, CLOCK_MONS.len();
    /// Подложка под часами: индекс в BACKDROPS.
    Backdrop(usize) = 790, BACKDROPS.len();

    // ---- погода ----
    /// Показывать погоду вкл/выкл.
    WeatherOn = 740;
    /// Обновить погоду сейчас.
    WeatherRefresh = 741;
    /// Положение погоды: индекс в POSITIONS.
    WeatherPos(usize) = 750, POSITIONS.len();
    /// На каком мониторе погода: индекс в CLOCK_MONS.
    WeatherMon(usize) = 760, CLOCK_MONS.len();
    /// Размер погоды: индекс в SCALES.
    WeatherScale(usize) = 770, SCALES.len();

    // ---- программа ----
    /// Открыть config.ini.
    Config = 300;
    /// Открыть папку пользователя с обоями.
    Folder = 301;
    /// Запускать вместе с Windows вкл/выкл.
    Autostart = 302;
    /// Выход.
    Exit = 303;
    /// Открыть журнал.
    OpenLog = 700;
    /// Открыть папку программы.
    OpenDir = 701;
    /// Открыть окно настроек.
    Settings = 702;
    /// Сообщить о проблеме на GitHub.
    Report = 703;
    /// Горячие клавиши вкл/выкл.
    Hotkeys = 704;
    /// Тема окна настроек: индекс в UI_THEMES.
    UiTheme(usize) = 720, UI_THEMES.len();
    /// Язык интерфейса: индекс в UI_LANGS.
    UiLang(usize) = 960, UI_LANGS.len();
    /// Обновить до найденной версии.
    UpdateNow = 970;
    /// Проверить обновления сейчас.
    UpdateCheck = 971;
    /// Проверять обновления автоматически вкл/выкл.
    UpdateAuto = 972;
    /// Страница выпуска («что нового»).
    UpdatePage = 973;
}

/// Годятся ли номера: у каждой команды свой (диапазоны не пересекаются), ни один не равен нулю
/// (0 — «ничего не выбрано», так отвечает TrackPopupMenu, и номер пунктов-подписей без команды)
/// и все помещаются в 16 бит (столько Windows отводит номеру команды меню).
const fn ranges_are_valid(ranges: &[(&str, usize, usize)]) -> bool {
    let mut i = 0;
    while i < ranges.len() {
        let (_, a, a_len) = ranges[i];
        if a == 0 || a_len == 0 || a + a_len > 0x1_0000 {
            return false;
        }
        let mut j = i + 1;
        while j < ranges.len() {
            let (_, b, b_len) = ranges[j];
            if a < b + b_len && b < a + a_len {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

// Проверка при сборке: добавили команду с занятым номером или список дорос до соседа — программа не соберётся.
const _: () = assert!(
    ranges_are_valid(Command::RANGES),
    "номера команд меню пересекаются, равны нулю или не помещаются в 16 бит — см. таблицу commands!"
);

/// Что выбрано для времени суток в расписании тем.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SchedPick {
    /// «Как основные» — своих категорий у этого времени суток нет.
    Same,
    /// Отметить / снять категорию: индекс в wallpaper::TOPICS.
    Topic(usize),
}

impl Command {
    /// Команда расписания тем: время суток `slot` (индекс в config::SLOTS) и что для него выбрано.
    pub(crate) const fn sched(slot: usize, pick: SchedPick) -> Command {
        Command::Sched(
            slot * SCHED_STRIDE
                + match pick {
                    SchedPick::Same => SCHED_SAME,
                    SchedPick::Topic(i) => i,
                },
        )
    }
}

/// Разобрать данные команды `Command::Sched`: время суток и что для него выбрано.
/// None вместо выбора — номер из запаса между последней категорией и «как основные»: такая команда ничего не делает.
pub(crate) fn sched_parts(data: usize) -> (usize, Option<SchedPick>) {
    let (slot, pick) = (data / SCHED_STRIDE, data % SCHED_STRIDE);
    let pick = match pick {
        SCHED_SAME => Some(SchedPick::Same),
        i if i < TOPICS.len() => Some(SchedPick::Topic(i)),
        _ => None,
    };
    (slot, pick)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;

    // Каждый номер из каждого диапазона — это команда, и она переводится обратно в тот же номер.
    #[test]
    fn every_id_round_trips() {
        let mut seen = 0;
        for &(name, base, len) in Command::RANGES {
            for id in base..base + len {
                let cmd = Command::from_id(id).unwrap_or_else(|| panic!("{name}: номер {id} не стал командой"));
                assert_eq!(cmd.id(), id, "{name}: {cmd:?} вернулась другим номером");
                // и это команда из своей строки таблицы, а не соседней
                assert!(format!("{cmd:?}").starts_with(name), "{name}: номер {id} стал {cmd:?}");
                seen += 1;
            }
        }
        assert!(seen > 500, "в таблице команд подозрительно мало номеров: {seen}");
    }

    // Номера вне таблицы командами не становятся: ни 0 («ничего не выбрано»), ни соседние с диапазонами.
    #[test]
    fn ids_outside_the_table_are_not_commands() {
        let taken = |id: usize| Command::RANGES.iter().any(|&(_, base, len)| (base..base + len).contains(&id));
        assert_eq!(Command::from_id(0), None);
        assert_eq!(Command::from_id(usize::MAX), None);
        for id in 0..0x1_0000 {
            assert_eq!(Command::from_id(id).is_some(), taken(id), "номер {id}");
        }
    }

    // У каждой команды своя строка в списке занятых номеров, и имена в нём не повторяются.
    #[test]
    fn range_names_are_unique() {
        let mut names: Vec<&str> = Command::RANGES.iter().map(|r| r.0).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before);
    }

    // Сама проверка при сборке работает: выдуманные списки с ошибками она не пропускает.
    #[test]
    fn range_check_catches_mistakes() {
        assert!(ranges_are_valid(Command::RANGES));
        assert!(ranges_are_valid(&[("a", 10, 5), ("b", 15, 1)]), "вплотную — не пересечение");
        assert!(!ranges_are_valid(&[("a", 10, 5), ("b", 14, 1)]), "сосед внутри чужого диапазона");
        assert!(!ranges_are_valid(&[("b", 14, 1), ("a", 10, 5)]), "порядок строк не важен");
        assert!(!ranges_are_valid(&[("a", 10, 5), ("b", 10, 5)]), "тот же номер дважды");
        assert!(!ranges_are_valid(&[("a", 0, 1)]), "0 занят под «ничего не выбрано»");
        assert!(!ranges_are_valid(&[("a", 10, 0)]), "пустой диапазон");
        assert!(!ranges_are_valid(&[("a", 0xFFFF, 2)]), "не помещается в 16 бит");
        // выдуманный сосед внутри диапазона стилей
        let mut all = Command::RANGES.to_vec();
        all.push(("выдуманный", Command::Style(STYLES.len() - 1).id(), 1));
        assert!(!ranges_are_valid(&all));
    }

    // Номера команд прежние: по ним Windows сообщает о выбранном пункте, и менять их незачем.
    #[test]
    fn well_known_ids_stay_put() {
        assert_eq!(Command::Next.id(), 100);
        assert_eq!(Command::Style(0).id(), 210);
        assert_eq!(Command::Seconds.id(), 225);
        assert_eq!(Command::FavMon(0).id(), 1100);
        assert_eq!(Command::BanMon(MON_MENU_MAX - 1).id(), 1129);
        assert_eq!(Command::VideoPick(VPICK_MAX - 1).id(), 1399);
        assert_eq!(Command::Exit.id(), 303);
        assert_eq!(Command::from_id(303), Some(Command::Exit));
        assert_eq!(Command::from_id(441), Some(Command::Font(1)));
    }

    // расписание тем: время суток и выбор складываются в номер и разбираются обратно
    #[test]
    fn schedule_commands_round_trip() {
        for slot in 0..config::SLOTS.len() {
            let picks = (0..TOPICS.len()).map(SchedPick::Topic).chain([SchedPick::Same]);
            for pick in picks {
                let Command::Sched(data) = Command::sched(slot, pick) else {
                    panic!("sched собрала не команду расписания");
                };
                assert_eq!(sched_parts(data), (slot, Some(pick)));
                assert_eq!(Command::from_id(Command::sched(slot, pick).id()), Some(Command::Sched(data)));
            }
        }
        assert_eq!(Command::sched(0, SchedPick::Topic(0)).id(), 1400);
        assert_eq!(Command::sched(1, SchedPick::Same).id(), 1499);
        assert_eq!(Command::sched(3, SchedPick::Same).id(), 1599);
        // запас между последней категорией и «как основные» — номер есть, выбора нет
        if TOPICS.len() < SCHED_SAME {
            assert_eq!(sched_parts(2 * SCHED_STRIDE + TOPICS.len()), (2, None));
        }
    }

    // расписание тем: времён суток в номерах меню столько же, сколько списков категорий в настройках
    // (остальное про эти номера проверяется прямо при сборке — см. выше, рядом с SCHED_SAME)
    #[test]
    fn schedule_slots_match_settings() {
        assert_eq!(config::SLOTS.len(), config::Config::default().topics_slot.len());
    }

    // в config.ini пишется имя варианта, в меню — подпись: имена не должны повторяться, подписи — быть пустыми
    // (имя — это слово варианта перечисления или, у шрифтов, сама строка из списка)
    #[test]
    fn list_names_are_unique() {
        fn check<V: ToString>(list_name: &str, items: &[(V, &str)]) {
            let names: Vec<String> = items.iter().map(|x| x.0.to_string()).collect();
            for (i, (name, (_, label))) in names.iter().zip(items).enumerate() {
                if name.is_empty() {
                    continue; // разделитель в списке шрифтов
                }
                assert!(!label.is_empty(), "{list_name}: у «{name}» нет подписи");
                assert!(!names[..i].contains(name), "{list_name}: «{name}» встречается дважды");
            }
        }
        check("SOURCES", &SOURCES);
        check("WALL_MODES", &WALL_MODES);
        check("ANIMS", &ANIMS);
        check("LIVE_MODES", &LIVE_MODES);
        check("LIVE_EFFECTS", &LIVE_EFFECTS);
        check("VIDEO_SOURCES", &VIDEO_SOURCES);
        check("CLOCK_MONS", &CLOCK_MONS);
        check("BACKDROPS", &BACKDROPS);
        check("STYLES", &STYLES);
        check("LANGS", &LANGS);
        check("POSITIONS", &POSITIONS);
        check("FONTS", &FONTS);
        check("FONTS2", &FONTS2);
        check("UI_THEMES", &UI_THEMES);
        check("UI_LANGS", &UI_LANGS);
    }
}
