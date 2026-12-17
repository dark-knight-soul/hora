// Автозапуск вместе с Windows: запись в реестре текущего пользователя (раздел Run).
// Здесь всё, что читает и пишет эту запись, — и для работающей программы, и для установщика.
use crate::util::{log, wide};
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

pub(crate) const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
pub(crate) const APP_NAME: &str = "Hora";
pub(crate) const OLD_APP_NAME: &str = "WallClock"; // прежнее название (запись автозапуска переносим)

/// Значение записи автозапуска: путь к программе в кавычках (без них путь с пробелами —
/// «C:\\Program Files\\…» — Windows разрезала бы на программу и её параметры).
fn run_value(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

/// Что сделать с автозапуском при старте программы.
#[derive(Debug, PartialEq)]
struct Migration {
    /// Удалить запись под прежним названием программы (WallClock).
    delete_old: bool,
    /// Записать автозапуск заново — с нынешним путём к программе.
    rewrite: bool,
}

/// `installed` — эта копия установленная (не переносная); `old_entry` — есть запись под прежним
/// названием; `target` — куда ведёт нынешняя запись (None — её нет); `exists` — есть ли такой файл.
/// Запись переписываем, когда переносим её со старого названия или когда она ведёт в никуда
/// (программу переложили в другую папку). Если автозапуск выключен (записи нет вовсе) — не включаем
/// его сами.
///
/// Переносная копия запись не трогает вовсе. Раньше она забирала себе запись, ведущую в никуда, —
/// и копия, запущенная «посмотреть» из другой папки, становилась автозапуском вместо установленной
/// Hora. Себе переносная копия включает автозапуск только по просьбе — переключателем в «Прочее».
fn plan_migration(installed: bool, old_entry: bool, target: Option<&Path>, exists: impl FnOnce(&Path) -> bool) -> Migration {
    if !installed {
        return Migration {
            delete_old: false,
            rewrite: false,
        };
    }
    let dangling = target.is_some_and(|p| !exists(p));
    Migration {
        delete_old: old_entry,
        rewrite: old_entry || dangling,
    }
}

/// Есть ли в разделе Run запись с таким именем (и это строка).
fn run_entry_exists(name: &str) -> bool {
    let (key, name) = (wide(RUN_KEY), wide(name));
    let (no_type, no_buf) = (std::ptr::null_mut(), std::ptr::null_mut());
    let mut size: u32 = 0;
    // SAFETY: имена раздела и записи — строки с нулём на конце (util::wide), они живут до конца функции.
    // Буфер для значения не передаём (null) — функция только сообщает размер в `size`.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            no_type,
            no_buf,
            &mut size,
        ) == 0
    }
}

/// Удалить запись из раздела Run. Возвращает ответ Windows: 0 — удалена, 2 — её и не было.
fn delete_run_entry(name: &str) -> u32 {
    // SAFETY: обе строки заканчиваются нулём и живут до конца вызова.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(name).as_ptr()) }
}

/// Ответ Windows «такой записи нет» (ERROR_FILE_NOT_FOUND).
const NO_SUCH_ENTRY: u32 = 2;

/// Удалось ли переключить автозапуск. `on` — включали или выключали, `code` — ответ Windows
/// (0 — успех). Выключали, а записи и так нет — тоже успех: автозапуск выключен, как и просили.
fn switched(on: bool, code: u32) -> bool {
    code == 0 || (!on && code == NO_SUCH_ENTRY)
}

/// Включён ли автозапуск именно этой копии. Запись, ведущая к другой копии Hora (установленной или
/// переносной из другой папки), здесь не считается: иначе переключатель в переносной копии
/// показывал бы «включено», а нажатие на него удаляло бы автозапуск той, другой копии.
pub(crate) fn autostart_enabled() -> bool {
    let me = std::env::current_exe().ok();
    points_to(autostart_target().as_deref(), me.as_deref())
}

/// Ведёт ли запись автозапуска (`target`, None — записи нет) к этой программе (`me`).
fn points_to(target: Option<&Path>, me: Option<&Path>) -> bool {
    matches!((target, me), (Some(t), Some(m)) if crate::util::same_path(t, m))
}

/// Программа раньше называлась WallClock: запись автозапуска под старым именем переносим
/// на новое, а путь к программе обновляем (её могли переложить в другую папку). Только для
/// установленной копии (`installed`) — см. plan_migration.
pub(crate) fn migrate_autostart(installed: bool) {
    let plan = plan_migration(installed, run_entry_exists(OLD_APP_NAME), autostart_target().as_deref(), |p| {
        p.is_file()
    });
    if plan.delete_old {
        let _ = delete_run_entry(OLD_APP_NAME);
        log("автозапуск перенесён: WallClock → Hora");
    }
    if plan.rewrite {
        set_autostart(true);
    }
}

/// Куда указывает запись автозапуска (путь к exe без кавычек). Разбор значения — общий с
/// установщиком (setup.rs), чтобы запись читалась одинаково при запуске и при удалении.
pub(crate) fn autostart_target() -> Option<PathBuf> {
    run_target(APP_NAME)
}

/// Куда ведёт запись автозапуска (путь к exe без кавычек).
pub(crate) fn run_target(name: &str) -> Option<PathBuf> {
    let (key, name) = (wide(RUN_KEY), wide(name));
    let (flags, none) = (RRF_RT_REG_SZ, std::ptr::null_mut());
    // SAFETY: key и name — наши строки с нулём на конце. Первый вызов только спрашивает размер
    // значения в байтах (буфер не задан). Во втором передаём свой буфер не меньше этого размера
    // (size / 2 + 1 чисел по два байта) и сам размер в size — больше Windows не запишет; если
    // значение за это время выросло, вернётся ошибка, а не запись за край буфера.
    unsafe {
        let mut size: u32 = 0;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            none,
            std::ptr::null_mut(),
            &mut size,
        ) != 0
            || size == 0
        {
            return None;
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            flags,
            none,
            buf.as_mut_ptr() as *mut _,
            &mut size,
        ) != 0
        {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(run_value_exe(&String::from_utf16_lossy(&buf[..n])))
    }
}

/// Путь к программе из строки автозапуска. В реестре лежит командная строка: путь в кавычках и,
/// возможно, параметры после них. Без кавычек берём строку целиком: в пути бывают пробелы
/// («Program Files»), и угадывать, где он кончился, нельзя.
pub(crate) fn run_value_exe(value: &str) -> PathBuf {
    let v = value.trim();
    let exe = match v.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => v.trim_end_matches('"'),
    };
    PathBuf::from(exe.trim())
}

/// Включить или выключить автозапуск. false — Windows не дала изменить запись (причина — в журнале).
pub(crate) fn set_autostart(on: bool) -> bool {
    let code = if on {
        let exe = std::env::current_exe().unwrap_or_default();
        let val = wide(&run_value(&exe));
        let (key, name, bytes) = (wide(RUN_KEY), wide(APP_NAME), (val.len() * 2) as u32);
        // SAFETY: имена — строки с нулём на конце; значение — буфер `val`, его длина в байтах передана точно
        // (символов × 2, вместе с завершающим нулём); всё живёт до конца вызова.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, val.as_ptr() as _, bytes) }
    } else {
        delete_run_entry(APP_NAME)
    };
    let ok = switched(on, code);
    if !ok {
        let what = if on { "включить" } else { "выключить" };
        log(&format!("автозапуск: не удалось {what} — Windows ответила кодом {code}"));
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    // Раньше ответ Windows не проверялся вовсе: запись не изменилась — а программа молчала.
    #[test]
    fn registry_answer_tells_whether_autostart_switched() {
        assert!(switched(true, 0));
        assert!(switched(false, 0));
        // выключали, а записи и так нет — автозапуск выключен, всё в порядке
        assert!(switched(false, NO_SUCH_ENTRY));
        // включали, а Windows ответила «нет такого» (раздела Run нет) — запись не появилась
        assert!(!switched(true, NO_SUCH_ENTRY));
        // нет доступа (5) — неудача в обе стороны
        assert!(!switched(true, 5));
        assert!(!switched(false, 5));
    }

    #[test]
    fn run_value_is_quoted_path() {
        assert_eq!(run_value(Path::new("C:\\Hora\\Hora.exe")), "\"C:\\Hora\\Hora.exe\"");
        // путь с пробелами и кириллицей остаётся одним целым — в кавычках
        assert_eq!(
            run_value(Path::new("C:\\Program Files\\Мои программы\\Hora.exe")),
            "\"C:\\Program Files\\Мои программы\\Hora.exe\""
        );
        // строка для реестра — с нулём на конце, длина в байтах считается вместе с ним
        let w = wide(&run_value(Path::new("C:\\a.exe")));
        assert_eq!(w.last(), Some(&0));
        assert_eq!(w.len(), "\"C:\\a.exe\"".len() + 1);
    }

    #[test]
    fn old_name_entry_is_moved_to_new_name() {
        // была запись WallClock: удаляем её и пишем запись Hora — что бы ни было с нынешней
        for target in [None, Some(Path::new("C:\\Hora\\Hora.exe"))] {
            for exists in [false, true] {
                assert_eq!(
                    plan_migration(true, true, target, |_| exists),
                    Migration {
                        delete_old: true,
                        rewrite: true
                    }
                );
            }
        }
    }

    #[test]
    fn dangling_entry_is_rewritten() {
        // программу переложили: запись ведёт на файл, которого нет, — обновляем путь
        let moved = plan_migration(true, false, Some(Path::new("C:\\Old\\Hora.exe")), |_| false);
        assert_eq!(
            moved,
            Migration {
                delete_old: false,
                rewrite: true
            }
        );
        // запись ведёт на существующий файл — не трогаем
        let fine = plan_migration(true, false, Some(Path::new("C:\\Hora\\Hora.exe")), |_| true);
        assert_eq!(
            fine,
            Migration {
                delete_old: false,
                rewrite: false
            }
        );
    }

    #[test]
    fn disabled_autostart_stays_disabled() {
        // записи нет вовсе: пользователь автозапуск выключил — сами его не включаем
        let plan = plan_migration(true, false, None, |_| panic!("проверять нечего — записи нет"));
        assert_eq!(
            plan,
            Migration {
                delete_old: false,
                rewrite: false
            }
        );
    }

    // Переносную копию запустили из другой папки, а запись автозапуска вела в никуда: раньше копия
    // забирала её себе, и после перезагрузки вместо установленной Hora стартовала она.
    #[test]
    fn portable_copy_never_takes_over_autostart() {
        let nothing = Migration {
            delete_old: false,
            rewrite: false,
        };
        for old_entry in [false, true] {
            for target in [None, Some(Path::new("C:\\Gone\\Hora.exe"))] {
                for exists in [false, true] {
                    assert_eq!(plan_migration(false, old_entry, target, |_| exists), nothing);
                }
            }
        }
    }

    #[test]
    fn switch_shows_only_this_copys_autostart() {
        let me = Path::new("C:\\Users\\u\\AppData\\Local\\Programs\\Hora\\Hora.exe");
        assert!(points_to(Some(me), Some(me)));
        // регистр букв в пути Windows не различает
        let upper = Path::new("C:\\USERS\\U\\APPDATA\\LOCAL\\PROGRAMS\\HORA\\Hora.exe");
        assert!(points_to(Some(upper), Some(me)));
        // запись ведёт к другой копии — для этой автозапуск выключен
        assert!(!points_to(Some(Path::new("D:\\Portable\\Hora.exe")), Some(me)));
        // записи нет или свой путь неизвестен — выключен
        assert!(!points_to(None, Some(me)));
        assert!(!points_to(Some(me), None));
    }

    #[test]
    fn names_are_what_windows_and_old_versions_expect() {
        // эти строки — имена в реестре: поменяешь — автозапуск прежних установок потеряется
        assert_eq!(RUN_KEY, "Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        assert_eq!(APP_NAME, "Hora");
        assert_eq!(OLD_APP_NAME, "WallClock");
    }
    #[test]
    fn run_value_parsing() {
        let exe = Path::new(r"C:\Users\me\AppData\Local\Programs\Hora\Hora.exe");
        let quoted = format!("\"{}\"", exe.display());
        // так пишет сама программа: путь в кавычках
        assert_eq!(run_value_exe(&quoted), exe);
        assert_eq!(run_value_exe(&format!("  {quoted}  ")), exe, "пробелы по краям");
        // после кавычек — параметры: путь кончается на закрывающей кавычке
        assert_eq!(run_value_exe(&format!("{quoted} --tray --x \"y z\"")), exe);
        // без кавычек — строка целиком, пробелы в пути остаются на месте
        assert_eq!(
            run_value_exe(r"C:\Program Files\Hora\Hora.exe"),
            Path::new(r"C:\Program Files\Hora\Hora.exe")
        );
        assert_eq!(run_value_exe(r"  C:\Hora\Hora.exe "), Path::new(r"C:\Hora\Hora.exe"));
        // кривые значения не роняют разбор
        assert_eq!(
            run_value_exe(r#"C:\Hora\Hora.exe""#),
            Path::new(r"C:\Hora\Hora.exe"),
            "лишняя кавычка в конце"
        );
        assert_eq!(
            run_value_exe(r#""C:\Hora\Hora.exe"#),
            Path::new(r"C:\Hora\Hora.exe"),
            "кавычку не закрыли"
        );
        assert_eq!(
            run_value_exe(r#"" C:\Hora\Hora.exe ""#),
            Path::new(r"C:\Hora\Hora.exe"),
            "пробелы внутри кавычек"
        );
        assert_eq!(run_value_exe(""), Path::new(""));
        assert_eq!(run_value_exe("\"\""), Path::new(""));
    }
}
