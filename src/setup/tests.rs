// Тесты установки и удаления. Реестр, Program Files, запрос прав администратора и запущенную
// программу не трогают: проверяются разбор строк и работа с файлами во временных папках.
use super::*;

#[test]
fn same_path_ignores_case_and_trailing_slash() {
    let a = Path::new(r"C:\Program Files\Hora");
    assert!(same_path(a, a));
    assert!(same_path(a, Path::new(r"c:\program files\HORA")), "регистр букв");
    assert!(same_path(a, Path::new(r"C:\Program Files\Hora\")), "черта на конце");
    assert!(same_path(Path::new(r"C:\Program Files\Hora\\"), a), "несколько черт на конце");
    assert!(
        same_path(Path::new(r"D:\Программы\Hora"), Path::new(r"d:\ПРОГРАММЫ\hora\")),
        "регистр кириллицы"
    );
    // похожие, но другие папки
    assert!(!same_path(a, Path::new(r"C:\Program Files\Hora2")));
    assert!(!same_path(a, Path::new(r"C:\Program Files")));
    assert!(!same_path(a, Path::new(r"C:\Program Files\Hora\bin")));
    assert!(!same_path(a, Path::new(r"D:\Program Files\Hora")));
    assert!(!same_path(a, Path::new("")));
}

#[test]
fn setup_names() {
    let installers = [
        "HoraSetup.exe",
        "horasetup.exe",
        "HORASETUP.EXE",
        "HoraSetup (1).exe",
        "Hora-0.8.0-setup.exe",
        "setup",
    ];
    for yes in installers {
        assert!(is_setup_name(yes), "{yes}");
    }
    // сама программа, скачанное обновление и «setup» только в расширении — не установщик
    for no in ["Hora.exe", "hora", "Hora-0.9.0.exe", "Hora.setup", "", "set up.exe"] {
        assert!(!is_setup_name(no), "{no}");
    }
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

#[test]
fn inside_dir_ignores_case() {
    let dir = Path::new(r"C:\Users\Me\AppData\Local\Programs\Hora");
    assert!(inside_dir(Path::new(r"C:\Users\Me\AppData\Local\Programs\Hora\Hora.exe"), dir));
    // тот самый случай: в автозапуске путь записан другим регистром
    assert!(inside_dir(Path::new(r"c:\users\me\appdata\local\programs\hora\hora.exe"), dir));
    assert!(inside_dir(Path::new(r"C:\USERS\ME\APPDATA\LOCAL\PROGRAMS\HORA\HORA.EXE"), dir));
    assert!(
        inside_dir(Path::new(r"D:\Программы\HORA\Hora.exe"), Path::new(r"d:\ПРОГРАММЫ\hora")),
        "кириллица"
    );
    assert!(
        inside_dir(Path::new(r"C:\Users\Me\AppData\Local\Programs\Hora\bin\Hora.exe"), dir),
        "глубже"
    );
    assert!(
        inside_dir(Path::new(r"C:\Hora\Hora.exe"), Path::new(r"C:\Hora\")),
        "черта на конце папки"
    );
    assert!(inside_dir(Path::new("C:/Hora/Hora.exe"), Path::new(r"C:\Hora")), "прямые черты");
    // соседняя папка с похожим началом имени — чужая (переносная копия рядом)
    assert!(!inside_dir(Path::new(r"C:\Users\Me\AppData\Local\Programs\Hora2\Hora.exe"), dir));
    assert!(!inside_dir(Path::new(r"C:\Users\Me\AppData\Local\Programs\Hora.exe"), dir));
    assert!(
        !inside_dir(Path::new(r"D:\Users\Me\AppData\Local\Programs\Hora\Hora.exe"), dir),
        "другой диск"
    );
    assert!(!inside_dir(Path::new(r"C:\Users\Me"), dir), "путь короче папки");
    assert!(!inside_dir(Path::new(""), dir));
    assert!(
        !inside_dir(Path::new(r"C:\Hora\Hora.exe"), Path::new("")),
        "пустая папка ничего не содержит"
    );
    // вместе с разбором значения из реестра: кавычки, параметры и другой регистр
    let target = run_value_exe(r#""c:\users\me\appdata\local\programs\hora\Hora.exe" --tray"#);
    assert!(inside_dir(&target, dir));
    assert!(!inside_dir(&run_value_exe(r#""D:\Portable\Hora\Hora.exe""#), dir));
}

#[test]
fn uninstall_commands() {
    let exe = r"C:\Program Files\Hora\Hora.exe";
    assert_eq!(uninstall_command(exe, false), r#""C:\Program Files\Hora\Hora.exe" --uninstall"#);
    assert_eq!(
        uninstall_command(exe, true),
        r#""C:\Program Files\Hora\Hora.exe" --uninstall --silent"#
    );
}

#[test]
fn uninstall_registry_values() {
    let exe = Path::new(r"C:\Program Files\Hora\Hora.exe");
    let dir = Path::new(r"C:\Program Files\Hora");
    let v = uninstall_values(exe, dir, 4321);
    let text = |name: &str| match v.iter().find(|(n, _)| *n == name) {
        Some((_, RegValue::Text(s))) => s.clone(),
        other => panic!("{name}: {other:?}"),
    };
    let number = |name: &str| match v.iter().find(|(n, _)| *n == name) {
        Some((_, RegValue::Number(x))) => *x,
        other => panic!("{name}: {other:?}"),
    };
    // без этих значений Windows не покажет программу в списке или не сможет её удалить
    assert_eq!(text("DisplayName"), "Hora");
    assert_eq!(text("DisplayVersion"), env!("CARGO_PKG_VERSION"));
    assert_eq!(text("UninstallString"), r#""C:\Program Files\Hora\Hora.exe" --uninstall"#);
    assert_eq!(
        text("QuietUninstallString"),
        r#""C:\Program Files\Hora\Hora.exe" --uninstall --silent"#
    );
    assert_eq!(text("InstallLocation"), r"C:\Program Files\Hora");
    assert_eq!(text("DisplayIcon"), r"C:\Program Files\Hora\Hora.exe,0");
    assert_eq!(text("Publisher"), "Hora");
    assert_eq!((number("NoModify"), number("NoRepair"), number("EstimatedSize")), (1, 1, 4321));
    // имена не повторяются: второе значение с тем же именем затёрло бы первое
    let mut names: Vec<&str> = v.iter().map(|(n, _)| *n).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), v.len());
}

#[test]
fn write_values_reports_first_error() {
    let values = uninstall_values(Path::new(r"C:\Hora\Hora.exe"), Path::new(r"C:\Hora"), 1);
    // всё записалось
    let mut seen = Vec::new();
    let ok = write_values(&values, |name, _| {
        seen.push(name.to_string());
        0
    });
    assert_eq!(ok, Ok(()));
    assert_eq!(seen.len(), values.len(), "каждое значение записано один раз");
    assert_eq!(seen, values.iter().map(|(n, _)| n.to_string()).collect::<Vec<_>>(), "по порядку");

    // одно значение не записалось: ошибка с его именем и кодом, остальные всё равно пробуем
    let mut tried = 0;
    let err = write_values(&values, |name, _| {
        tried += 1;
        if name == "UninstallString" {
            5
        } else {
            0
        }
    });
    assert_eq!(err, Err(("UninstallString", 5)));
    assert_eq!(tried, values.len());

    // не записалось ничего (нет прав): возвращается самая первая ошибка
    let mut code = 100;
    let err = write_values(&values, |_, _| {
        code += 1;
        code
    });
    assert_eq!(err, Err(("DisplayName", 101)));

    // значения доходят до записи теми же, что в списке
    let mut size = None;
    let _ = write_values(&values, |name, value| {
        if name == "EstimatedSize" {
            size = Some(value == &RegValue::Number(1));
        }
        0
    });
    assert_eq!(size, Some(true));
    assert_eq!(write_values(&[], |_, _| 5), Ok(()), "нечего писать — нет и ошибки");
}

#[test]
fn delete_script_uses_variable() {
    let ping = Path::new(r"C:\Windows\System32\PING.EXE");
    let s = delete_script(ping);
    // /d — не выполнять автозапуск cmd из реестра (его задаёт пользователь), /c — выполнить и выйти
    assert!(s.starts_with("/d /c "), "{s}");
    // папка упоминается только через переменную, и каждый раз в кавычках (в пути бывают пробелы и «&»)
    assert_eq!(s.matches("\"%HORA_DIR%\"").count(), 3, "{s}");
    assert_eq!(s.matches("HORA_DIR").count(), 3, "без кавычек переменная не встречается: {s}");
    assert!(s.contains("rmdir /s /q \"%HORA_DIR%\""), "{s}");
    // ping — по полному пути и в кавычках
    assert!(s.contains(r#""C:\Windows\System32\PING.EXE" -n 2 127.0.0.1"#), "{s}");
    // все кавычки парные — иначе cmd разобрал бы команду не так
    assert_eq!(s.matches('"').count() % 2, 0, "{s}");
    // не больше 60 попыток — команда не висит вечно
    assert!(s.contains("for /l %i in (1,1,60) do "), "{s}");
}

#[test]
fn delete_command_keeps_dir_out_of_command_line() {
    let sys = Path::new(r"C:\Windows\System32");
    // «вредный» путь: будь он вставлен в текст команды, cmd выполнил бы его куски как команды
    let dir = Path::new(r"C:\Users\me\Programs\Hora & calc.exe %PATH% ^ (x)");
    let c = delete_command(sys, dir);
    assert_eq!(Path::new(c.get_program()), sys.join("cmd.exe"), "cmd — по полному пути из System32");
    assert_eq!(c.get_current_dir(), Some(sys), "и работает не в удаляемой папке");
    // командная строка от пути не зависит вовсе: в ней только текст из delete_script
    let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(args, [delete_script(&sys.join("PING.EXE"))]);
    assert!(!args[0].contains("calc") && !args[0].contains(r"C:\Users"));
    let other: Vec<String> = delete_command(sys, Path::new(r"D:\X"))
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, other);
    // а сам путь уходит переменной окружения — целиком и без изменений
    let envs: Vec<_> = c.get_envs().collect();
    assert_eq!(envs, [(std::ffi::OsStr::new("HORA_DIR"), Some(dir.as_os_str()))]);
}

// ---------------- установка файла программы (на временной папке) ----------------

/// Временная папка теста: своя у каждого теста и процесса, удаляется при выходе из теста.
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("hora-setup-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl std::ops::Deref for Tmp {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Имена всего, что лежит в папке, по алфавиту.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// В тестах занятый файл ждём недолго.
const QUICK: Retry = Retry {
    tries: 3,
    pause: std::time::Duration::from_millis(10),
};

#[test]
fn place_program_installs_and_updates() {
    let tmp = Tmp::new("place");
    // первая установка: папки ещё нет (и её родителя тоже)
    let dir = tmp.join("Programs").join("Hora");
    let exe = place_program(b"installer 1", &dir, QUICK).unwrap();
    assert_eq!(exe, dir.join("Hora.exe"));
    assert_eq!(std::fs::read(&exe).unwrap(), b"installer 1");
    // установка поверх прежней версии
    assert_eq!(place_program(b"installer 2, longer", &dir, QUICK).unwrap(), exe);
    assert_eq!(std::fs::read(&exe).unwrap(), b"installer 2, longer");
    // чужие файлы в папке не тронуты, временной копии нет
    std::fs::write(dir.join("portable.txt"), "").unwrap();
    place_program(b"installer 3", &dir, QUICK).unwrap();
    assert_eq!(names(&dir), ["Hora.exe", "portable.txt"]);
}

#[test]
fn place_program_keeps_old_version_on_failure() {
    let tmp = Tmp::new("place-fail");
    let dir = tmp.join("Hora");
    let exe = place_program(b"old version", &dir, QUICK).unwrap();
    // программа ещё работает (не закрылась за отведённое время): файл занят
    let busy = lock_file(&exe).unwrap();
    let err = place_program(b"new version", &dir, QUICK).unwrap_err();
    assert!(!err.is_empty(), "у ошибки есть текст для пользователя");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old version", "прежняя версия цела");
    assert_eq!(names(&dir), ["Hora.exe"], "недописанной копии рядом не осталось");
    drop(busy);
    // обрыв посреди прошлой установки оставил хвост — новой установке он не мешает
    std::fs::write(dir.join("Hora.exe.new"), b"half").unwrap();
    place_program(b"new version", &dir, QUICK).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new version");
    assert_eq!(names(&dir), ["Hora.exe"]);
    // на месте папки установки лежит файл — папку не создать, понятная ошибка
    let blocked = tmp.join("blocked");
    std::fs::write(&blocked, b"file, not a folder").unwrap();
    let err = place_program(b"x", &blocked, QUICK).unwrap_err();
    assert!(err.contains("blocked"), "{err}");
    assert_eq!(std::fs::read(&blocked).unwrap(), b"file, not a folder");
}

// Установщик берёт под замок собственный файл и ставит то, что прочитано через замок.
#[test]
fn installer_file_is_read_under_lock() {
    let tmp = Tmp::new("installer");
    let me = tmp.join("HoraSetup.exe");
    std::fs::write(&me, b"the installer").unwrap();
    let (lock, data) = read_installer(&me, QUICK).unwrap();
    assert_eq!(data, b"the installer");
    // пока идёт установка, файл не подменить: ни переписать, ни удалить, ни переименовать,
    // ни подложить другой на его имя
    let evil = tmp.join("evil.exe");
    std::fs::write(&evil, b"evil").unwrap();
    assert!(std::fs::write(&me, b"evil").is_err(), "переписать");
    assert!(std::fs::remove_file(&me).is_err(), "удалить");
    assert!(std::fs::rename(&me, tmp.join("moved.exe")).is_err(), "переименовать");
    assert!(std::fs::rename(&evil, &me).is_err(), "подложить другой");
    // в папку установки уходит прочитанное через замок
    let exe = place_program(&data, &tmp.join("Hora"), QUICK).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"the installer");
    drop(lock);
    // что бы потом ни сделали с файлом установщика, на установленную программу это не влияет
    std::fs::rename(&evil, &me).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"the installer");
    // файла нет или он занят на запись — отказ с понятным текстом, а не установка «чего получится»
    let err = read_installer(&tmp.join("нет.exe"), QUICK).unwrap_err();
    assert!(!err.is_empty());
    let writer = std::fs::OpenOptions::new().write(true).open(&me).unwrap();
    assert!(read_installer(&me, QUICK).is_err());
    drop(writer);
}

// Как в жизни: установщик берёт под замок свой собственный, уже работающий файл. Работающий exe
// Windows и так не даёт переписать, но переименовать (и подложить другой) — даёт; под замком — нет.
#[test]
fn running_installer_can_lock_itself() {
    use std::io::Read;
    let me = std::env::current_exe().unwrap();
    let lock = lock_file(&me).unwrap();
    // через замок читается сам exe (целиком тестовую программу не читаем: она большая)
    let mut start = [0u8; 2];
    (&lock).read_exact(&mut start).unwrap();
    assert_eq!(&start, b"MZ");
    // второй замок на тот же файл взять можно: так делает процесс с правами администратора,
    // пока процесс пользователя держит свой
    assert!(lock_file(&me).is_ok());
    drop(lock);
}

// ---------------- диалоги ----------------

#[test]
fn uninstall_has_its_own_title() {
    assert_ne!(TITLE, TITLE_UNINSTALL);
    assert!(TITLE_UNINSTALL.contains("Удаление") && TITLE.contains("Установка"));
}

// Диалоги установщика — это TaskDialogIndirect из comctl32 ШЕСТОЙ версии. Её выбирает манифест
// exe, а не папка: если загрузить библиотеку «не так» (например, по полному пути из System32),
// придёт пятая версия без этой функции, и вместо диалогов останутся простые окна сообщений.
// У тестовой программы тот же манифест, что у настоящей (его вшивает build.rs).
#[test]
fn task_dialog_comes_from_common_controls_6() {
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    assert!(task_dialog_fn().is_some(), "TaskDialogIndirect не нашлась — диалоги сломаны");
    let lib = crate::util::load_system_dll("comctl32.dll");
    let mut buf = [0u16; 1024];
    // SAFETY: lib — загруженная библиотека; buf — наш буфер, его настоящая длина названа
    let n = unsafe { GetModuleFileNameW(lib, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&buf[..n]).to_lowercase();
    // библиотека пришла из хранилища WinSxS (сборка Common-Controls 6.x), а не из папки рядом с exe
    assert!(path.contains("common-controls") && path.contains("_6."), "{path}");
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_string_lossy().to_lowercase();
    assert!(!path.starts_with(&exe_dir), "{path}");
}

#[test]
fn silent_key() {
    let args = |line: &[&str]| -> Vec<String> { line.iter().map(|s| s.to_string()).collect() };
    assert!(has_silent(&args(&["HoraSetup.exe", "--silent"])));
    assert!(has_silent(&args(&["HoraSetup.exe", "--all-users", "--SILENT"])));
    assert!(has_silent(&args(&["Hora.exe", "--uninstall-system", "--Silent"])));
    assert!(!has_silent(&args(&["HoraSetup.exe"])));
    assert!(!has_silent(&args(&["HoraSetup.exe", "--silently", "silent", "-silent"])));
    // имя самой программы — не ключ
    assert!(!has_silent(&args(&["--silent"])));
    assert!(!has_silent(&[]));
}

#[test]
fn personal_data_survives_a_declined_uninstall() {
    // установка «для себя» или мы уже администратор — системную часть убираем сами
    assert!(may_remove_personal(true, None));
    // «для всех»: помощник с правами отчитался об успехе
    assert!(may_remove_personal(false, Some(0)));
    // в окне UAC нажали «Нет» — настройки, избранное и автозапуск остаются
    assert!(!may_remove_personal(false, None));
    // помощник запустился, но удалить не смог
    assert!(!may_remove_personal(false, Some(1)));
}
