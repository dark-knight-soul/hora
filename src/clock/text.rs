// Что написать на часах: время (12/24 часа), дата, день недели, месяц и «время словами».
// Только текст — без шрифтов и размеров (они в styles).
use super::SysTime;
use crate::config::{Config, Lang};

pub(super) const DAYS_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub(super) const DAYS_RU: [&str; 7] = ["воскресенье", "понедельник", "вторник", "среда", "четверг", "пятница", "суббота"];
pub(super) const DAYS_RU_SHORT: [&str; 7] = ["вс", "пн", "вт", "ср", "чт", "пт", "сб"];
pub(super) const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
pub(super) const MONTHS_RU: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

pub(super) struct Texts {
    pub(super) day: String,
    pub(super) day_short: String,
    pub(super) date_full: String,  // 13 НОЯБРЯ 2026 / NOVEMBER 13, 2026
    pub(super) date_short: String, // 13 НОЯБРЯ / NOVEMBER 13
    pub(super) time: String,       // 14:05 или 2:05 (без AM/PM)
    pub(super) ampm: String,       // "" | AM | PM
    pub(super) hh: String,
    pub(super) mm: String,
    pub(super) ss: String,
    pub(super) dnum: String,  // 13
    pub(super) month: String, // НОЯБРЯ / NOVEMBER
}

pub(super) fn texts(cfg: &Config, st: &SysTime) -> Texts {
    let en = cfg.lang == Lang::En;
    let dow = (st.wDayOfWeek as usize) % 7;
    let mon = (st.wMonth as usize).clamp(1, 12) - 1;
    let h24 = cfg.is_24h();
    let mut h = st.wHour as u32;
    let mut ampm = String::new();
    if !h24 {
        ampm = if h < 12 { "AM".into() } else { "PM".into() };
        h %= 12;
        if h == 0 {
            h = 12;
        }
    }
    let mut time = if h24 {
        format!("{:02}:{:02}", h, st.wMinute)
    } else {
        format!("{}:{:02}", h, st.wMinute)
    };
    if cfg.seconds {
        time += &format!(":{:02}", st.wSecond);
    }
    // мигающее двоеточие: в нечётные секунды — «пустое двоеточие» U+E000 той же ширины
    // (есть только в шрифтах Hora Pixel и Hora Block — cfg.blinking() это и проверяет)
    if cfg.blinking() && st.wSecond % 2 == 1 {
        time = time.replace(':', "\u{E000}");
    }
    let (day, day_short, date_full, date_short) = if en {
        (
            DAYS_EN[dow].to_uppercase(),
            DAYS_EN[dow][..3].to_uppercase(),
            format!("{} {}, {}", MONTHS_EN[mon], st.wDay, st.wYear).to_uppercase(),
            format!("{} {}", MONTHS_EN[mon], st.wDay).to_uppercase(),
        )
    } else {
        (
            DAYS_RU[dow].to_uppercase(),
            DAYS_RU_SHORT[dow].to_uppercase(),
            format!("{} {} {}", st.wDay, MONTHS_RU[mon], st.wYear).to_uppercase(),
            format!("{} {}", st.wDay, MONTHS_RU[mon]).to_uppercase(),
        )
    };
    Texts {
        day,
        day_short,
        date_full,
        date_short,
        time,
        ampm,
        hh: format!("{:02}", h),
        mm: format!("{:02}", st.wMinute),
        ss: format!("{:02}", st.wSecond),
        dnum: st.wDay.to_string(),
        month: if en {
            MONTHS_EN[mon].to_uppercase()
        } else {
            MONTHS_RU[mon].to_uppercase()
        },
    }
}

/// Время словами с округлением до 5 минут: (верхняя строка, крупная строка).
pub(super) fn words(en: bool, st: &SysTime) -> (String, String) {
    let mut h = st.wHour as usize;
    let mut m5 = (st.wMinute as usize + 2) / 5 * 5;
    if m5 == 60 {
        m5 = 0;
        h = (h + 1) % 24;
    }
    // к «без …» и «… минут второго» относится следующий час
    let h12 = if h.is_multiple_of(12) { 12 } else { h % 12 };
    let next = h12 % 12 + 1;
    if en {
        const N: [&str; 13] = [
            "", "ONE", "TWO", "THREE", "FOUR", "FIVE", "SIX", "SEVEN", "EIGHT", "NINE", "TEN", "ELEVEN", "TWELVE",
        ];
        if m5 == 0 {
            return match h {
                12 => ("IT'S".into(), "NOON".into()),
                0 => ("IT'S".into(), "MIDNIGHT".into()),
                _ => ("IT'S".into(), format!("{} O'CLOCK", N[h12])),
            };
        }
        let (top, hour) = match m5 {
            5 => ("FIVE PAST", h12),
            10 => ("TEN PAST", h12),
            15 => ("QUARTER PAST", h12),
            20 => ("TWENTY PAST", h12),
            25 => ("TWENTY-FIVE PAST", h12),
            30 => ("HALF PAST", h12),
            35 => ("TWENTY-FIVE TO", next),
            40 => ("TWENTY TO", next),
            45 => ("QUARTER TO", next),
            50 => ("TEN TO", next),
            _ => ("FIVE TO", next),
        };
        (top.into(), N[hour].into())
    } else {
        const CARD: [&str; 13] = [
            "",
            "ЧАС",
            "ДВА",
            "ТРИ",
            "ЧЕТЫРЕ",
            "ПЯТЬ",
            "ШЕСТЬ",
            "СЕМЬ",
            "ВОСЕМЬ",
            "ДЕВЯТЬ",
            "ДЕСЯТЬ",
            "ОДИННАДЦАТЬ",
            "ДВЕНАДЦАТЬ",
        ];
        const ORD: [&str; 13] = [
            "",
            "ПЕРВОГО",
            "ВТОРОГО",
            "ТРЕТЬЕГО",
            "ЧЕТВЁРТОГО",
            "ПЯТОГО",
            "ШЕСТОГО",
            "СЕДЬМОГО",
            "ВОСЬМОГО",
            "ДЕВЯТОГО",
            "ДЕСЯТОГО",
            "ОДИННАДЦАТОГО",
            "ДВЕНАДЦАТОГО",
        ];
        if m5 == 0 {
            return match h {
                12 => ("РОВНО".into(), "ПОЛДЕНЬ".into()),
                0 => ("РОВНО".into(), "ПОЛНОЧЬ".into()),
                _ => {
                    let unit = match h12 {
                        1 => "",
                        2..=4 => " ЧАСА",
                        _ => " ЧАСОВ",
                    };
                    ("РОВНО".into(), format!("{}{}", CARD[h12], unit))
                }
            };
        }
        match m5 {
            5 => ("ПЯТЬ МИНУТ".into(), ORD[next].into()),
            10 => ("ДЕСЯТЬ МИНУТ".into(), ORD[next].into()),
            15 => ("ЧЕТВЕРТЬ".into(), ORD[next].into()),
            20 => ("ДВАДЦАТЬ МИНУТ".into(), ORD[next].into()),
            25 => ("ДВАДЦАТЬ ПЯТЬ МИНУТ".into(), ORD[next].into()),
            30 => ("ПОЛОВИНА".into(), ORD[next].into()),
            35 => ("БЕЗ ДВАДЦАТИ ПЯТИ".into(), CARD[next].into()),
            40 => ("БЕЗ ДВАДЦАТИ".into(), CARD[next].into()),
            45 => ("БЕЗ ЧЕТВЕРТИ".into(), CARD[next].into()),
            50 => ("БЕЗ ДЕСЯТИ".into(), CARD[next].into()),
            _ => ("БЕЗ ПЯТИ".into(), CARD[next].into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::time::at;
    use super::*;
    use crate::config::{Style, TimeFormat};

    fn cfg(lang: Lang, time_format: TimeFormat) -> Config {
        Config {
            lang,
            time_format,
            seconds: false,
            blink_colon: false,
            style: Style::Hero,
            ..Config::default()
        }
    }

    // мигающее двоеточие: в нечётную секунду «:» заменяется пустым символом той же ширины,
    // и только в пиксельных стилях своим шрифтом
    #[test]
    fn blinking_colon() {
        let mut st = at("2026-11-14T14:05:07");
        let mut c = Config {
            style: Style::Pixel,
            blink_colon: true,
            ..cfg(Lang::Ru, TimeFormat::H24)
        };
        assert_eq!(texts(&c, &st).time, "14\u{E000}05");
        st.wSecond = 8;
        assert_eq!(texts(&c, &st).time, "14:05");
        st.wSecond = 7;
        c.font = "Jura".into(); // выбор шрифта в «Оформлении» пиксельному стилю не мешает
        assert_eq!(texts(&c, &st).time, "14\u{E000}05");
        c.font = "auto".into();
        c.style = Style::Minimal;
        assert_eq!(texts(&c, &st).time, "14:05");
        assert!(!c.every_second());
        c.style = Style::Block;
        assert!(c.every_second());
        // с секундами мигают оба двоеточия
        c.seconds = true;
        assert_eq!(texts(&c, &st).time, "14\u{E000}05\u{E000}07");
    }

    #[test]
    fn time_24_hours() {
        let t = texts(&cfg(Lang::Ru, TimeFormat::H24), &at("2026-03-07T09:41:05"));
        assert_eq!((t.time.as_str(), t.ampm.as_str()), ("09:41", ""));
        assert_eq!((t.hh.as_str(), t.mm.as_str(), t.ss.as_str()), ("09", "41", "05"));
        assert_eq!(texts(&cfg(Lang::En, TimeFormat::H24), &at("2026-03-07T00:00:00")).time, "00:00");
        assert_eq!(texts(&cfg(Lang::En, TimeFormat::H24), &at("2026-03-07T23:59:59")).time, "23:59");
        let with_sec = Config {
            seconds: true,
            ..cfg(Lang::Ru, TimeFormat::H24)
        };
        assert_eq!(texts(&with_sec, &at("2026-03-07T09:41:05")).time, "09:41:05");
    }

    #[test]
    fn time_12_hours() {
        let c = cfg(Lang::Ru, TimeFormat::H12);
        let t = |s: &str| {
            let t = texts(&c, &at(s));
            (t.time, t.ampm, t.hh)
        };
        // полночь и полдень — это 12, а не 0; час без ведущего нуля, но hh (для стиля «часы над минутами») — с нулём
        assert_eq!(t("2026-03-07T00:07:00"), ("12:07".into(), "AM".into(), "12".into()));
        assert_eq!(t("2026-03-07T09:41:05"), ("9:41".into(), "AM".into(), "09".into()));
        assert_eq!(t("2026-03-07T11:59:00"), ("11:59".into(), "AM".into(), "11".into()));
        assert_eq!(t("2026-03-07T12:00:00"), ("12:00".into(), "PM".into(), "12".into()));
        assert_eq!(t("2026-03-07T13:05:00"), ("1:05".into(), "PM".into(), "01".into()));
        assert_eq!(t("2026-03-07T23:58:00"), ("11:58".into(), "PM".into(), "11".into()));
        let with_sec = Config {
            seconds: true,
            ..cfg(Lang::En, TimeFormat::H12)
        };
        assert_eq!(texts(&with_sec, &at("2026-03-07T21:05:59")).time, "9:05:59");
    }

    // «авто»: в русском — 24 часа, в английском — 12
    #[test]
    fn time_format_auto_follows_language() {
        let st = at("2026-03-07T15:30:00");
        assert_eq!(texts(&cfg(Lang::Ru, TimeFormat::Auto), &st).time, "15:30");
        let en = texts(&cfg(Lang::En, TimeFormat::Auto), &st);
        assert_eq!((en.time.as_str(), en.ampm.as_str()), ("3:30", "PM"));
    }

    #[test]
    fn date_in_russian() {
        let t = texts(&cfg(Lang::Ru, TimeFormat::H24), &at("2026-03-07T09:41:05"));
        assert_eq!((t.day.as_str(), t.day_short.as_str()), ("СУББОТА", "СБ"));
        assert_eq!((t.date_full.as_str(), t.date_short.as_str()), ("7 МАРТА 2026", "7 МАРТА"));
        assert_eq!((t.dnum.as_str(), t.month.as_str()), ("7", "МАРТА"));
        assert_eq!(
            texts(&cfg(Lang::Ru, TimeFormat::H24), &at("2026-12-31T00:00:00")).date_full,
            "31 ДЕКАБРЯ 2026"
        );
    }

    #[test]
    fn date_in_english() {
        let t = texts(&cfg(Lang::En, TimeFormat::H24), &at("2026-03-07T09:41:05"));
        assert_eq!((t.day.as_str(), t.day_short.as_str()), ("SATURDAY", "SAT"));
        assert_eq!((t.date_full.as_str(), t.date_short.as_str()), ("MARCH 7, 2026", "MARCH 7"));
        assert_eq!((t.dnum.as_str(), t.month.as_str()), ("7", "MARCH"));
    }

    #[test]
    fn every_day_and_month_named() {
        // неделя с воскресенья 1 марта 2026 по субботу 7 марта
        let ru = ["ВОСКРЕСЕНЬЕ", "ПОНЕДЕЛЬНИК", "ВТОРНИК", "СРЕДА", "ЧЕТВЕРГ", "ПЯТНИЦА", "СУББОТА"];
        let ru_short = ["ВС", "ПН", "ВТ", "СР", "ЧТ", "ПТ", "СБ"];
        let en = ["SUNDAY", "MONDAY", "TUESDAY", "WEDNESDAY", "THURSDAY", "FRIDAY", "SATURDAY"];
        for d in 0..7 {
            let st = at(&format!("2026-03-{:02}T12:00:00", d + 1));
            let (r, e) = (
                texts(&cfg(Lang::Ru, TimeFormat::H24), &st),
                texts(&cfg(Lang::En, TimeFormat::H24), &st),
            );
            assert_eq!((r.day.as_str(), r.day_short.as_str()), (ru[d], ru_short[d]));
            assert_eq!((e.day.as_str(), e.day_short.as_str()), (en[d], &en[d][..3]));
        }
        let months_ru = [
            "ЯНВАРЯ",
            "ФЕВРАЛЯ",
            "МАРТА",
            "АПРЕЛЯ",
            "МАЯ",
            "ИЮНЯ",
            "ИЮЛЯ",
            "АВГУСТА",
            "СЕНТЯБРЯ",
            "ОКТЯБРЯ",
            "НОЯБРЯ",
            "ДЕКАБРЯ",
        ];
        for (m, name) in months_ru.iter().enumerate() {
            let st = at(&format!("2026-{:02}-01T12:00:00", m + 1));
            assert_eq!(texts(&cfg(Lang::Ru, TimeFormat::H24), &st).month, *name);
            assert_eq!(texts(&cfg(Lang::En, TimeFormat::H24), &st).month, MONTHS_EN[m].to_uppercase());
        }
    }

    // мусор в полях времени (месяц 0 или 13, день недели 9) не роняет программу
    #[test]
    fn odd_fields_do_not_panic() {
        let mut st = at("2026-03-07T09:41:05");
        st.wMonth = 0;
        st.wDayOfWeek = 9;
        assert_eq!(texts(&cfg(Lang::Ru, TimeFormat::H24), &st).month, "ЯНВАРЯ");
        assert_eq!(texts(&cfg(Lang::En, TimeFormat::H24), &st).day, "TUESDAY"); // 9 % 7 = 2
        st.wMonth = 13;
        assert_eq!(texts(&cfg(Lang::Ru, TimeFormat::H24), &st).month, "ДЕКАБРЯ");
    }

    fn w(en: bool, time: &str) -> (String, String) {
        words(en, &at(&format!("2026-03-07T{time}:00")))
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    #[test]
    fn words_in_russian() {
        assert_eq!(w(false, "12:00"), pair("РОВНО", "ПОЛДЕНЬ"));
        assert_eq!(w(false, "00:00"), pair("РОВНО", "ПОЛНОЧЬ"));
        // час / два часа / пять часов
        assert_eq!(w(false, "01:00"), pair("РОВНО", "ЧАС"));
        assert_eq!(w(false, "13:00"), pair("РОВНО", "ЧАС"));
        assert_eq!(w(false, "02:00"), pair("РОВНО", "ДВА ЧАСА"));
        assert_eq!(w(false, "16:00"), pair("РОВНО", "ЧЕТЫРЕ ЧАСА"));
        assert_eq!(w(false, "05:00"), pair("РОВНО", "ПЯТЬ ЧАСОВ"));
        assert_eq!(w(false, "23:00"), pair("РОВНО", "ОДИННАДЦАТЬ ЧАСОВ"));
        // первая половина часа — «… минут следующего», вторая — «без … следующий»
        assert_eq!(w(false, "13:05"), pair("ПЯТЬ МИНУТ", "ВТОРОГО"));
        assert_eq!(w(false, "13:15"), pair("ЧЕТВЕРТЬ", "ВТОРОГО"));
        assert_eq!(w(false, "13:20"), pair("ДВАДЦАТЬ МИНУТ", "ВТОРОГО"));
        assert_eq!(w(false, "13:30"), pair("ПОЛОВИНА", "ВТОРОГО"));
        assert_eq!(w(false, "13:35"), pair("БЕЗ ДВАДЦАТИ ПЯТИ", "ДВА"));
        assert_eq!(w(false, "13:45"), pair("БЕЗ ЧЕТВЕРТИ", "ДВА"));
        assert_eq!(w(false, "13:55"), pair("БЕЗ ПЯТИ", "ДВА"));
        // после 12 идёт «первого» и «час»
        assert_eq!(w(false, "12:05"), pair("ПЯТЬ МИНУТ", "ПЕРВОГО"));
        assert_eq!(w(false, "00:30"), pair("ПОЛОВИНА", "ПЕРВОГО"));
        assert_eq!(w(false, "12:35"), pair("БЕЗ ДВАДЦАТИ ПЯТИ", "ЧАС"));
        assert_eq!(w(false, "11:40"), pair("БЕЗ ДВАДЦАТИ", "ДВЕНАДЦАТЬ"));
    }

    #[test]
    fn words_in_english() {
        assert_eq!(w(true, "12:00"), pair("IT'S", "NOON"));
        assert_eq!(w(true, "00:00"), pair("IT'S", "MIDNIGHT"));
        assert_eq!(w(true, "15:00"), pair("IT'S", "THREE O'CLOCK"));
        assert_eq!(w(true, "15:05"), pair("FIVE PAST", "THREE"));
        assert_eq!(w(true, "15:15"), pair("QUARTER PAST", "THREE"));
        assert_eq!(w(true, "15:25"), pair("TWENTY-FIVE PAST", "THREE"));
        assert_eq!(w(true, "15:30"), pair("HALF PAST", "THREE"));
        assert_eq!(w(true, "15:40"), pair("TWENTY TO", "FOUR"));
        assert_eq!(w(true, "15:45"), pair("QUARTER TO", "FOUR"));
        assert_eq!(w(true, "12:50"), pair("TEN TO", "ONE"));
        assert_eq!(w(true, "23:35"), pair("TWENTY-FIVE TO", "TWELVE"));
    }

    // минуты округляются до ближайших пяти; 58 минут — это уже следующий час
    #[test]
    fn words_round_to_five_minutes() {
        assert_eq!(w(false, "13:02"), pair("РОВНО", "ЧАС"));
        assert_eq!(w(false, "13:03"), pair("ПЯТЬ МИНУТ", "ВТОРОГО"));
        assert_eq!(w(false, "13:07"), pair("ПЯТЬ МИНУТ", "ВТОРОГО"));
        assert_eq!(w(false, "13:58"), pair("РОВНО", "ДВА ЧАСА"));
        assert_eq!(w(false, "11:58"), pair("РОВНО", "ПОЛДЕНЬ"));
        assert_eq!(w(false, "23:58"), pair("РОВНО", "ПОЛНОЧЬ"));
        assert_eq!(w(true, "23:58"), pair("IT'S", "MIDNIGHT"));
        assert_eq!(w(true, "14:57"), pair("FIVE TO", "THREE"));
        assert_eq!(w(true, "14:58"), pair("IT'S", "THREE O'CLOCK"));
    }
}
