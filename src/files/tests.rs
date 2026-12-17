// Тесты надёжной записи файлов. Файлы лежат во временных папках.
use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hora-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Временная папка теста: своя у каждого теста и процесса, удаляется при выходе из теста
/// (и тогда, когда тест упал).
struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Self {
        Tmp(temp_dir(tag))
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

/// В тестах занятый файл ждём недолго: три попытки по 10 мс.
const QUICK: Retry = Retry {
    tries: 3,
    pause: Duration::from_millis(10),
};

// ---------------- замена файла: put_in_place ----------------

#[test]
fn put_in_place_replaces_whole_file() {
    let dir = Tmp::new("place");
    let target = dir.join("Hora.exe");
    // первой установки ещё не было — файл просто появляется
    assert_eq!(put_in_place(b"new program", &target, QUICK), Ok(()));
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
    // поверх прежнего: содержимое новое целиком — и когда оно короче, и когда длиннее
    assert_eq!(put_in_place(b"v2", &target, QUICK), Ok(()));
    assert_eq!(std::fs::read(&target).unwrap(), b"v2");
    let long = vec![7u8; 300_000];
    assert_eq!(put_in_place(&long, &target, QUICK), Ok(()));
    assert_eq!(std::fs::read(&target).unwrap(), long);
    assert_eq!(names(&dir), ["Hora.exe"], "временной копии не остаётся");
    assert_eq!(new_path(&target), dir.join("Hora.exe.new"));
}

#[test]
fn put_in_place_clears_leftover_from_last_time() {
    // прошлый раз оборвался посреди записи: рядом остался недописанный Hora.exe.new
    let dir = Tmp::new("place-tail");
    let target = dir.join("Hora.exe");
    std::fs::write(&target, b"old program").unwrap();
    std::fs::write(new_path(&target), b"half of some other vers").unwrap();
    assert_eq!(put_in_place(b"new program", &target, QUICK), Ok(()));
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
    assert_eq!(names(&dir), ["Hora.exe"]);
}

#[test]
fn put_in_place_keeps_old_file_when_target_is_busy() {
    let dir = Tmp::new("place-busy");
    let target = dir.join("Hora.exe");
    std::fs::write(&target, b"old program").unwrap();
    // как у ещё не закрывшейся программы: файл открыт, заменить и удалить его нельзя
    let busy = lock_file(&target).unwrap();
    let err = put_in_place(b"new program", &target, QUICK).unwrap_err();
    assert!(matches!(err, PlaceError::Swap(_)), "{err:?}");
    assert!(!err.detail().is_empty() && err.to_string().contains(err.detail()));
    assert_eq!(std::fs::read(&target).unwrap(), b"old program", "прежний файл цел");
    assert_eq!(names(&dir), ["Hora.exe"], "временная копия убрана");
    // программа закрылась — та же замена проходит
    drop(busy);
    assert_eq!(put_in_place(b"new program", &target, QUICK), Ok(()));
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
}

#[test]
fn put_in_place_waits_for_closing_program() {
    let dir = Tmp::new("place-wait");
    let target = dir.join("Hora.exe");
    std::fs::write(&target, b"old program").unwrap();
    let busy = lock_file(&target).unwrap();
    let closing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(busy);
    });
    // попыток с запасом (до 10 с): программа «закрывается» через 150 мс
    let patient = Retry {
        tries: 500,
        pause: Duration::from_millis(20),
    };
    assert_eq!(put_in_place(b"new program", &target, patient), Ok(()));
    closing.join().unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
    assert_eq!(names(&dir), ["Hora.exe"]);
}

#[test]
fn put_in_place_keeps_old_file_when_copy_cannot_be_written() {
    let dir = Tmp::new("place-nowrite");
    let target = dir.join("Hora.exe");
    std::fs::write(&target, b"old program").unwrap();
    // на месте временной копии лежит то, что файлом не заменить (папка)
    std::fs::create_dir(new_path(&target)).unwrap();
    let err = put_in_place(b"new program", &target, QUICK).unwrap_err();
    assert!(matches!(err, PlaceError::Write(_)), "{err:?}");
    assert_eq!(std::fs::read(&target).unwrap(), b"old program", "прежний файл цел");
    std::fs::remove_dir(new_path(&target)).unwrap();
    // временную копию кто-то держит открытой (антивирус): ни убрать её, ни записать заново
    std::fs::write(new_path(&target), b"tail").unwrap();
    let held = lock_file(&new_path(&target)).unwrap();
    let err = put_in_place(b"new program", &target, QUICK).unwrap_err();
    assert!(matches!(err, PlaceError::Write(_)), "{err:?}");
    assert_eq!(std::fs::read(&target).unwrap(), b"old program");
    drop(held);
    // папки для файла нет вовсе
    let nowhere = dir.join("missing").join("Hora.exe");
    assert!(matches!(put_in_place(b"x", &nowhere, QUICK), Err(PlaceError::Write(_))));
    assert!(!nowhere.exists() && !dir.join("missing").exists());
    // пустое содержимое на место программы не ставится
    assert!(matches!(put_in_place(b"", &target, QUICK), Err(PlaceError::Write(_))));
    assert_eq!(std::fs::read(&target).unwrap(), b"old program");
    // «ноль попыток» — всё равно одна попытка, а не молчаливый отказ
    let once = Retry {
        tries: 0,
        pause: Duration::ZERO,
    };
    assert_eq!(put_in_place(b"new program", &target, once), Ok(()));
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
}

#[test]
fn put_in_place_does_not_carry_internet_mark() {
    // У скачанного файла есть метка «из интернета» — отдельный «поток» файла Zone.Identifier.
    // Прежнее копирование переносило её вместе с файлом, и её приходилось стирать.
    let dir = Tmp::new("place-zone");
    let target = dir.join("Hora.exe");
    std::fs::write(&target, b"old program").unwrap();
    let mark = |p: &Path| {
        let mut s = p.as_os_str().to_owned();
        s.push(":Zone.Identifier");
        PathBuf::from(s)
    };
    if std::fs::write(mark(&target), "[ZoneTransfer]\r\nZoneId=3\r\n").is_err() {
        eprintln!("put_in_place_does_not_carry_internet_mark: пропущен — диск не хранит потоки файлов");
        return;
    }
    assert!(std::fs::read(mark(&target)).is_ok());
    assert_eq!(put_in_place(b"new program", &target, QUICK), Ok(()));
    assert!(std::fs::read(mark(&target)).is_err(), "у нового файла метки нет");
}

// ---------------- замок ----------------

#[test]
fn read_locked_reads_through_the_lock() {
    let dir = Tmp::new("read-locked");
    let p = dir.join("Hora-1.0.0.exe");
    std::fs::write(&p, b"the program").unwrap();
    let (lock, data) = read_locked(&p).unwrap();
    assert_eq!(data, b"the program");
    // пока замок жив, файл не подменить
    assert!(std::fs::write(&p, b"evil").is_err(), "переписать");
    assert!(std::fs::OpenOptions::new().append(true).open(&p).is_err(), "дописать");
    assert!(std::fs::remove_file(&p).is_err(), "удалить");
    assert!(std::fs::rename(&p, dir.join("moved.exe")).is_err(), "переименовать");
    drop(lock);
    // файл, который кто-то держит открытым на запись, под замок взять нельзя — и это отказ, а не
    // чтение «как получится»
    let writer = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    assert!(read_locked(&p).is_err());
    drop(writer);
    assert!(read_locked(&dir.join("нет такого.exe")).is_err());
    // два замка на один файл уживаются (помощник без прав и помощник с правами администратора)
    let (first, _) = read_locked(&p).unwrap();
    let (second, again) = read_locked(&p).unwrap();
    assert_eq!(again, b"the program");
    drop((first, second));
}
