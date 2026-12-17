// Мониторы: список, основной монитор и выбор, на каких показывать часы и погоду.
use crate::config::{Config, MonitorChoice};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

#[derive(Clone, Copy)]
pub struct Mon {
    pub rect: RECT,
    pub work: RECT,
    pub primary: bool,
}

// SAFETY: вызывает только EnumDisplayMonitors из monitors(); lp — адрес локального Vec<Mon> оттуда же,
// он жив всё время перебора, и других ссылок на него в это время нет.
unsafe extern "system" fn enum_mon(h: HMONITOR, _dc: HDC, _r: *mut RECT, lp: LPARAM) -> BOOL {
    let v = &mut *(lp as *mut Vec<Mon>);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(h, &mut mi) != 0 {
        v.push(Mon {
            rect: mi.rcMonitor,
            work: mi.rcWork,
            primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    1
}

/// Все мониторы: сначала основной, дальше слева направо. Индекс в этом списке = номер монитора в программе.
pub fn monitors() -> Vec<Mon> {
    let mut v: Vec<Mon> = Vec::new();
    // SAFETY: адрес v передаём в enum_mon, перебор заканчивается до возврата из вызова — v всё это время жив
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(enum_mon),
            &mut v as *mut Vec<Mon> as LPARAM,
        );
    }
    v.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    if v.is_empty() {
        let (r, w) = primary_monitor();
        v.push(Mon {
            rect: r,
            work: w,
            primary: true,
        });
    }
    v
}

/// На каких мониторах показывать часы (индексы в списке monitors()).
pub fn clock_targets(cfg: &Config, mons: &[Mon]) -> Vec<usize> {
    monitor_targets(cfg.clock_monitor, mons)
}

/// На каких мониторах показывать погоду (индексы в списке monitors()).
pub fn weather_targets(cfg: &Config, mons: &[Mon]) -> Vec<usize> {
    monitor_targets(cfg.weather_monitor, mons)
}

/// Номера мониторов по выбору «основной / второй / все». Второго монитора нет — показываем на основном.
fn monitor_targets(choice: MonitorChoice, mons: &[Mon]) -> Vec<usize> {
    match choice {
        MonitorChoice::All => (0..mons.len()).collect(),
        MonitorChoice::Second => vec![if mons.len() > 1 { 1 } else { 0 }],
        MonitorChoice::Primary => vec![0],
    }
}

/// Возвращает (весь монитор, рабочая область без панели задач) основного монитора.
pub fn primary_monitor() -> (RECT, RECT) {
    // SAFETY: mi — локальная структура с верно заполненным размером; система пишет только в неё
    unsafe {
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) != 0 {
            (mi.rcMonitor, mi.rcWork)
        } else {
            let r = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
            (r, r)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mons(n: i32) -> Vec<Mon> {
        (0..n)
            .map(|i| {
                let r = RECT {
                    left: i * 1920,
                    top: 0,
                    right: (i + 1) * 1920,
                    bottom: 1080,
                };
                Mon {
                    rect: r,
                    work: r,
                    primary: i == 0,
                }
            })
            .collect()
    }

    fn clock_on(setting: MonitorChoice, n: i32) -> Vec<usize> {
        clock_targets(
            &Config {
                clock_monitor: setting,
                ..Config::default()
            },
            &mons(n),
        )
    }

    fn weather_on(setting: MonitorChoice, n: i32) -> Vec<usize> {
        weather_targets(
            &Config {
                weather_monitor: setting,
                ..Config::default()
            },
            &mons(n),
        )
    }

    #[test]
    fn clock_on_one_monitor() {
        assert_eq!(clock_on(MonitorChoice::Primary, 1), vec![0]);
        // второго монитора нет — часы остаются на единственном
        assert_eq!(clock_on(MonitorChoice::Second, 1), vec![0]);
        assert_eq!(clock_on(MonitorChoice::All, 1), vec![0]);
    }

    #[test]
    fn clock_on_two_monitors() {
        assert_eq!(clock_on(MonitorChoice::Primary, 2), vec![0]);
        assert_eq!(clock_on(MonitorChoice::Second, 2), vec![1]);
        assert_eq!(clock_on(MonitorChoice::All, 2), vec![0, 1]);
        assert_eq!(clock_on(MonitorChoice::All, 3), vec![0, 1, 2]);
        // «второй» — это именно второй, а не последний
        assert_eq!(clock_on(MonitorChoice::Second, 3), vec![1]);
        // непонятное слово в файле настроек — как «основной»
        assert_eq!(clock_on(MonitorChoice::default(), 2), vec![0]);
    }

    // погода выбирает монитор своей настройкой, независимо от часов
    #[test]
    fn weather_targets_use_own_setting() {
        assert_eq!(weather_on(MonitorChoice::Primary, 2), vec![0]);
        assert_eq!(weather_on(MonitorChoice::Second, 2), vec![1]);
        assert_eq!(weather_on(MonitorChoice::Second, 1), vec![0]);
        assert_eq!(weather_on(MonitorChoice::All, 2), vec![0, 1]);
        let cfg = Config {
            clock_monitor: MonitorChoice::All,
            weather_monitor: MonitorChoice::Second,
            ..Config::default()
        };
        assert_eq!(
            (clock_targets(&cfg, &mons(2)), weather_targets(&cfg, &mons(2))),
            (vec![0, 1], vec![1])
        );
    }

    // на живой системе: хотя бы один монитор, основной — первый и он один
    #[test]
    fn system_monitors_listed() {
        let m = monitors();
        assert!(!m.is_empty());
        assert!(m[0].primary);
        assert_eq!(m.iter().filter(|m| m.primary).count(), 1);
        assert!(m.iter().all(|m| m.rect.right > m.rect.left && m.rect.bottom > m.rect.top));
        let (rect, work) = primary_monitor();
        assert!(rect.right > rect.left && work.right > work.left);
        // рабочая область (без панели задач) лежит внутри монитора
        assert!(work.left >= rect.left && work.top >= rect.top && work.right <= rect.right && work.bottom <= rect.bottom);
    }
}
