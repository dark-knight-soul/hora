// Время для часов: текущее, пауза до следующей перерисовки и разбор времени для режима проверки.
use super::SysTime;
use crate::config::Config;

/// Текущее местное время.
pub(super) fn local_time() -> SysTime {
    // SAFETY: SYSTEMTIME — простая структура из чисел (все нули допустимы); система заполняет её целиком
    unsafe {
        let mut st: SysTime = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        st
    }
}

/// Сколько миллисекунд до следующей перерисовки (ровно на смене минуты/секунды).
pub fn ms_to_next_tick(cfg: &Config) -> u32 {
    ms_until_tick(cfg.every_second(), &local_time())
}

/// То же для заданного времени: до смены секунды (`every_second`) или минуты, с небольшим запасом,
/// чтобы таймер сработал уже ПОСЛЕ смены, а не за миг до неё.
fn ms_until_tick(every_second: bool, st: &SysTime) -> u32 {
    let ms = (st.wMilliseconds as u32).min(999);
    if every_second {
        1000 - ms + 15
    } else {
        // секунда 60 (високосная) у Windows не встречается, но вычитание не должно «уйти в минус»
        59u32.saturating_sub(st.wSecond as u32) * 1000 + (1000 - ms) + 30
    }
}

/// Разбирает время для режима проверки: «ГГГГ-ММ-ДДTЧЧ:ММ:СС» (вместо «T» можно пробел).
/// День недели считается из даты. Неверная строка или несуществующая дата — None.
pub(super) fn parse_render_time(s: &str) -> Option<SysTime> {
    let (date, time) = s.trim().split_once(['T', ' '])?;
    let mut d = date.split('-').map(|v| v.parse::<u16>().ok());
    let mut t = time.split(':').map(|v| v.parse::<u16>().ok());
    let (y, mo, day) = (d.next()??, d.next()??, d.next()??);
    let (h, mi, sec) = (t.next()??, t.next()??, t.next()??);
    if d.next().is_some() || t.next().is_some() {
        return None;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days_in = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1601..=9999).contains(&y) || !(1..=12).contains(&mo) || day == 0 || day > days_in[mo as usize - 1] {
        return None;
    }
    if h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    // день недели по формуле Сакамото: 0 — воскресенье (как в SYSTEMTIME)
    const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yy = y as i32 - if mo < 3 { 1 } else { 0 };
    let dow = (yy + yy / 4 - yy / 100 + yy / 400 + SHIFT[mo as usize - 1] + day as i32) % 7;
    // SAFETY: SYSTEMTIME — простая структура из чисел, все нули для неё допустимое значение
    let mut st: SysTime = unsafe { std::mem::zeroed() };
    st.wYear = y;
    st.wMonth = mo;
    st.wDay = day;
    st.wDayOfWeek = dow as u16;
    st.wHour = h;
    st.wMinute = mi;
    st.wSecond = sec;
    Some(st)
}

/// Для тестов (и соседних модулей тоже): время из строки «ГГГГ-ММ-ДДTЧЧ:ММ:СС».
#[cfg(test)]
pub(super) fn at(s: &str) -> SysTime {
    parse_render_time(s).expect("время в тесте задано верно")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Style;

    #[test]
    fn tick_on_next_second() {
        let mut st = at("2026-03-07T09:41:05");
        // до смены секунды + 15 мс запаса
        assert_eq!(ms_until_tick(true, &st), 1015);
        st.wMilliseconds = 250;
        assert_eq!(ms_until_tick(true, &st), 765);
        st.wMilliseconds = 999;
        assert_eq!(ms_until_tick(true, &st), 16);
    }

    #[test]
    fn tick_on_next_minute() {
        let mut st = at("2026-03-07T09:41:05");
        // 54 целых секунды + остаток текущей + 30 мс запаса
        assert_eq!(ms_until_tick(false, &st), 55_030);
        st.wSecond = 0;
        assert_eq!(ms_until_tick(false, &st), 60_030);
        st.wSecond = 59;
        st.wMilliseconds = 999;
        assert_eq!(ms_until_tick(false, &st), 31);
    }

    // мигающее двоеточие и секунды переводят часы на перерисовку раз в секунду
    #[test]
    fn tick_follows_settings() {
        let minute = Config {
            seconds: false,
            blink_colon: false,
            ..Config::default()
        };
        assert!((31..=60_030).contains(&ms_to_next_tick(&minute)));
        let seconds = Config {
            seconds: true,
            ..Config::default()
        };
        assert!((16..=1015).contains(&ms_to_next_tick(&seconds)));
        let blink = Config {
            seconds: false,
            blink_colon: true,
            style: Style::Pixel,
            ..Config::default()
        };
        assert!((16..=1015).contains(&ms_to_next_tick(&blink)));
        // в обычном стиле мигания нет — и чаще перерисовывать незачем
        let no_blink = Config {
            seconds: false,
            blink_colon: true,
            style: Style::Hero,
            ..Config::default()
        };
        assert!(ms_to_next_tick(&no_blink) >= 31);
    }

    // «невозможное» время (секунда 60, 1500 мс) не должно ронять программу и давать огромную паузу
    #[test]
    fn tick_survives_odd_time() {
        let mut st = at("2026-03-07T09:41:05");
        st.wSecond = 60;
        st.wMilliseconds = 1500;
        assert_eq!(ms_until_tick(false, &st), 31);
        assert_eq!(ms_until_tick(true, &st), 16);
    }

    #[test]
    fn render_time_parsed() {
        let st = at("2026-03-07T09:41:05");
        assert_eq!(
            (st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond),
            (2026, 3, 7, 9, 41, 5)
        );
        assert_eq!(st.wDayOfWeek, 6, "7 марта 2026 — суббота");
        // вместо «T» можно пробел, пробелы по краям не мешают
        let st = at(" 2026-11-14 23:58:37 ");
        assert_eq!((st.wMonth, st.wDay, st.wHour, st.wSecond, st.wDayOfWeek), (11, 14, 23, 37, 6));
    }

    #[test]
    fn day_of_week_from_date() {
        // 0 — воскресенье
        let known = [
            ("2000-01-01", 6),
            ("1970-01-01", 4),
            ("2024-02-29", 4),
            ("2026-12-16", 3),
            ("2026-03-08", 0),
            ("2100-03-01", 1),
        ];
        for (date, dow) in known {
            assert_eq!(at(&format!("{date}T00:00:00")).wDayOfWeek, dow, "{date}");
        }
    }

    #[test]
    fn bad_render_time_rejected() {
        for s in [
            "",
            "чушь",
            "2026-03-07",
            "2026-03-07T09:41",
            "2026-03-07T09:41:05:01",
            "2026-03-07-01T09:41:05",
            "2026-02-30T00:00:00",
            "2025-02-29T00:00:00",
            "2100-02-29T00:00:00",
            "2026-13-01T00:00:00",
            "2026-00-10T00:00:00",
            "2026-03-00T00:00:00",
            "2026-03-07T24:00:00",
            "2026-03-07T09:60:00",
            "2026-03-07T09:41:60",
            "1500-01-01T00:00:00",
            "2026-03-07T-1:00:00",
            "2026-3x-07T09:41:05",
        ] {
            assert!(parse_render_time(s).is_none(), "«{s}» не должно разбираться");
        }
        // 29 февраля високосного года — настоящая дата
        assert!(parse_render_time("2024-02-29T12:00:00").is_some());
        assert!(parse_render_time("2000-02-29T12:00:00").is_some());
    }
}
