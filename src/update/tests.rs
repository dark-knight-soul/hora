// Тесты обновления. В интернет не ходят, в реестр и в папки пользователя не пишут, прав
// администратора не просят и программу не запускают: всё, что помощник обновления делает
// «снаружи», здесь подменено (Fake), а файлы лежат во временных папках.
use super::*;

/// Подпись сходится с ключом выпусков? (Так проверяет программа: verify_with с PUBKEY.)
fn verify(data: &[u8], sig: &[u8]) -> bool {
    verify_with(&PUBKEY, data, sig)
}

/// Подпись строки «hora update test» настоящим ключом выпусков: её сделал tools\sign-release.ps1
/// (.NET ECDsaCng) — программа (BCrypt) должна это принять.
const REAL_SIG: [u8; 64] = [
    0x7E, 0x12, 0x58, 0x44, 0x9A, 0xC2, 0x92, 0x3F, 0x26, 0x53, 0x62, 0x1B, 0xF6, 0x43, 0xE4, 0x70, 0xF3, 0xE4, 0x59, 0x60, 0x0D, 0x18,
    0xB8, 0xCA, 0xFA, 0x6F, 0xE4, 0xE3, 0x2B, 0xBE, 0xAC, 0x33, 0xA1, 0x9C, 0xAF, 0xEC, 0x5E, 0x6F, 0x81, 0x14, 0x92, 0x0D, 0xDE, 0x08,
    0xE8, 0x0D, 0xA5, 0x0A, 0xE4, 0xF2, 0x05, 0x62, 0x41, 0xCD, 0xE8, 0x33, 0xDA, 0x3E, 0x8D, 0x91, 0x3C, 0xF1, 0xD1, 0xE0,
];

#[test]
fn versions() {
    assert!(newer("0.4.0", "0.3.0"));
    assert!(newer("v1.0", "0.9.9"));
    assert!(newer("0.10.0", "0.9.0"));
    assert!(!newer("0.3.0", "0.3.0"));
    assert!(!newer("0.3", "0.3.0"));
    assert!(!newer("abc", "0.1.0"));
}

#[test]
fn real_signature() {
    assert!(verify(b"hora update test", &REAL_SIG));
    assert!(!verify(b"hora update tesT", &REAL_SIG), "изменённый файл не проходит");
}

#[test]
fn signature() {
    // подпись чужим ключом или испорченный файл не проходят
    assert!(!verify(b"hello", &[0u8; 64]));
    assert!(!verify(b"hello", &[1u8; 10]));
}

#[test]
fn version_numbers() {
    assert_eq!(v4("0.9.1"), Some([0, 9, 1, 0]));
    assert_eq!(v4("v1.0"), Some([1, 0, 0, 0]));
    assert_eq!(v4("1.2.3-rc1"), Some([1, 2, 3, 0]));
    assert_eq!(v4("abc"), None);
    assert!(v4("0.10.0") > v4("0.9.9"));
}

/// Кусок exe с ресурсом версии, как его собирает build.rs: ключ в UTF-16, ноль и выравнивание,
/// затем VS_FIXEDFILEINFO.
fn fake_exe(ms: u32, ls: u32) -> Vec<u8> {
    let mut d = vec![0x4D, 0x5A, 0, 0, 0, 0];
    d.extend("VS_VERSION_INFO".encode_utf16().flat_map(u16::to_le_bytes));
    d.extend([0u8; 4]);
    for x in [0xFEEF_04BDu32, 0x0001_0000, ms, ls, ms, ls] {
        d.extend(x.to_le_bytes());
    }
    d
}

#[test]
fn version_inside_exe() {
    assert_eq!(embedded_version(&fake_exe(9, 1 << 16)), Some([0, 9, 1, 0]));
    assert_eq!(embedded_version(b"no version here"), None);
    // ключ встретился раньше, но структуры за ним нет — ищем дальше
    let mut d: Vec<u8> = "VS_VERSION_INFO".encode_utf16().flat_map(u16::to_le_bytes).collect();
    d.extend([7u8; 40]);
    d.extend(fake_exe(1 << 16, 0));
    assert_eq!(embedded_version(&d), Some([1, 0, 0, 0]));
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hora-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// Главное свойство замка: пока он держится, файл по этому пути нельзя подменить никаким
// способом, но Windows может его запустить.
#[test]
fn locked_file_cannot_be_swapped() {
    let dir = temp_dir("lock");
    let exe = dir.join("copy.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let lock = lock_file(&exe).unwrap();
    assert!(std::fs::OpenOptions::new().write(true).open(&exe).is_err(), "переписать");
    assert!(std::fs::remove_file(&exe).is_err(), "удалить");
    assert!(std::fs::rename(&exe, dir.join("moved.exe")).is_err(), "переименовать");
    let dir2 = dir.with_extension("moved");
    assert!(std::fs::rename(&dir, &dir2).is_err(), "переименовать папку целиком");
    assert!(std::fs::read(&exe).is_ok(), "читать можно");
    // запускать можно: копия тестовой программы с --list просто печатает список тестов
    let run = std::process::Command::new(&exe)
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    assert!(run.map(|s| s.success()).unwrap_or(false), "запустить под замком");
    drop(lock);
    assert!(std::fs::rename(&exe, dir.join("moved.exe")).is_ok(), "без замка — можно");
    let _ = std::fs::remove_dir_all(&dir);
}

// Помощник обновления берёт под замок собственный, уже работающий файл: работающий exe
// Windows и так не даёт переписать, но переименовать (и подложить другой) — даёт.
#[test]
fn running_exe_cannot_be_renamed_under_lock() {
    let me = std::env::current_exe().unwrap();
    let moved = me.with_extension("moved");
    let _lock = lock_file(&me).unwrap();
    let r = std::fs::rename(&me, &moved);
    if r.is_ok() {
        let _ = std::fs::rename(&moved, &me); // вернуть на место, чтобы не сломать остальные тесты
    }
    assert!(r.is_err());
}

#[test]
fn unsigned_file_is_rejected() {
    let dir = temp_dir("unsigned");
    let exe = dir.join("Hora-9.9.9.exe");
    std::fs::write(&exe, fake_exe(9 << 16 | 9, 9 << 16)).unwrap();
    assert!(lock_verified(&exe).is_err(), "подписи нет");
    std::fs::write(sig_path(&exe), [0u8; 64]).unwrap();
    assert!(lock_verified(&exe).is_err(), "подпись не та");
    assert!(start(&exe).is_err(), "и запускать такой файл нельзя");
    let _ = std::fs::remove_dir_all(&dir);
}

// Весь путь на настоящем подписанном выпуске. Работает только там, где он собран
// (release\HoraSetup.exe после package.ps1); на сервере сборки файла нет — тест пропускается.
#[test]
fn real_release_passes() {
    let exe = Path::new(env!("CARGO_MANIFEST_DIR")).join("release").join("HoraSetup.exe");
    if !exe.is_file() || !sig_path(&exe).is_file() {
        // на сервере сборки и у нового участника выпуска на диске нет — говорим об этом, а не молчим
        eprintln!("real_release_passes: пропущен — нет release\\HoraSetup.exe с подписью");
        return;
    }
    let ver = lock_verified(&exe).expect("подписанный выпуск должен пройти проверку").version;
    assert!(ver[0] > 0 || ver[1] > 0, "в выпуске есть номер версии");
    // тот же файл с подписью, но ждём другую версию — как при подмене на старый установщик
    assert_ne!(Some(ver), v4("99.0.0"));
}

#[test]
fn github_json() {
    let j = r#"{"tag_name":"v0.4.0","assets":[{"browser_download_url":"https://github.com/dark-knight-soul/hora/releases/download/v0.4.0/HoraSetup.exe"},
        {"browser_download_url":"https://evil.example/HoraSetup.exe.sig"}]}"#;
    assert_eq!(json_values(j, "tag_name"), vec!["v0.4.0".to_string()]);
    let urls: Vec<String> = json_values(j, "browser_download_url")
        .into_iter()
        .filter(|u| u.starts_with(DOWNLOAD_PREFIX))
        .collect();
    assert_eq!(urls.len(), 1, "ссылки не с GitHub-выпусков этого репозитория отбрасываются");
}

// ---- разбор ответа GitHub ----

const DL: &str = "https://github.com/dark-knight-soul/hora/releases/download";

/// Ответ GitHub в том виде, в каком он приходит: тег и список файлов выпуска со ссылками.
fn release_json(tag: &str, urls: &[&str]) -> String {
    let assets: Vec<String> = urls
        .iter()
        .map(|u| format!(r#"{{"name":"file","size":1,"browser_download_url":"{u}"}}"#))
        .collect();
    format!(
        r#"{{"url":"x","tag_name":"{tag}","name":"Hora {tag}","draft":false,"assets":[{}],"body":"notes"}}"#,
        assets.join(",")
    )
}

#[test]
fn json_values_spaces_and_order() {
    // пробелы, табуляция и переводы строк вокруг двоеточия — как в «красиво» отформатированном ответе
    assert_eq!(json_values(r#"{"tag_name" : "v1.2.3"}"#, "tag_name"), ["v1.2.3"]);
    assert_eq!(json_values("{\"tag_name\"\n\t:\r\n\t  \"v1.2.3\"\n}", "tag_name"), ["v1.2.3"]);
    assert_eq!(json_values(r#"{"tag_name":"v1.2.3"}"#, "tag_name"), ["v1.2.3"]);
    // несколько значений одного ключа — все, по порядку
    assert_eq!(json_values(r#"[{"u":"a"},{"u" :"b"},{"u": "c"}]"#, "u"), ["a", "b", "c"]);
    // пустое значение — тоже значение
    assert_eq!(json_values(r#"{"u":""}"#, "u"), [""]);
    // ключа нет вовсе
    assert!(json_values(r#"{"name":"v1.2.3"}"#, "tag_name").is_empty());
    assert!(json_values("", "tag_name").is_empty());
    // GitHub так не делает, но JSON разрешает писать «/» как «\/»
    assert_eq!(json_values(r#"{"u":"https:\/\/github.com\/a"}"#, "u"), ["https://github.com/a"]);
}

#[test]
fn json_values_key_without_string_value() {
    // у ключа нет строкового значения: null, число, вложенный объект, оборванный ответ
    for j in [
        r#"{"tag_name":null}"#,
        r#"{"tag_name":123}"#,
        r#"{"tag_name":{"x":1}}"#,
        r#"{"tag_name":["v1.0.0"]}"#,
        r#"{"tag_name"}"#,
        r#"{"tag_name":"#,
        r#"{"tag_name""#,
        r#"{"tag_name":"v1.0"#,
    ] {
        assert!(json_values(j, "tag_name").is_empty(), "{j}");
    }
    // такое же слово в роли ЗНАЧЕНИЯ другого ключа — не ключ; настоящий ключ дальше находится
    assert_eq!(json_values(r#"{"label":"tag_name","tag_name":"v2.0.0"}"#, "tag_name"), ["v2.0.0"]);
    assert!(json_values(r#"{"label":"tag_name","other":"v2.0.0"}"#, "tag_name").is_empty());
    // после ключа без значения разбор не сбивается
    assert_eq!(
        json_values(r#"{"tag_name":null,"inner":{"tag_name":"v3.0.0"}}"#, "tag_name"),
        ["v3.0.0"]
    );
    // похожие, но другие ключи не подходят
    assert!(json_values(r#"{"my_tag_name":"a","tag_name_2":"b","TAG_NAME":"c"}"#, "tag_name").is_empty());
}

#[test]
fn json_values_escaped_quotes() {
    // В описании выпуска (его пишет человек) могут стоять кавычки и даже слова «tag_name» и
    // «browser_download_url» со ссылкой. В JSON такие кавычки записаны как \" — и за ключ
    // их принимать нельзя: иначе текст описания подменил бы версию или адрес файла.
    let j = concat!(
        r#"{"name":"Hora \"beta\"","#,
        r#""body":"see \"tag_name\": \"v9.9.9\", \"browser_download_url\": "#,
        r#"\"https://github.com/dark-knight-soul/hora/releases/download/v9.9.9/HoraSetup.exe\"","#,
        r#""tag_name":"v0.9.0"}"#
    );
    assert_eq!(json_values(j, "tag_name"), ["v0.9.0"]);
    assert!(json_values(j, "browser_download_url").is_empty());
    assert_eq!(release_version(j).as_deref(), Ok("0.9.0"));
    // значение с кавычками внутри читается целиком, а не обрывается на первой из них
    assert_eq!(json_values(j, "name"), ["Hora \"beta\""]);
}

#[test]
fn release_version_from_tag() {
    assert_eq!(release_version(&release_json("v0.9.0", &[])).as_deref(), Ok("0.9.0"));
    assert_eq!(
        release_version(&release_json("0.9.1", &[])).as_deref(),
        Ok("0.9.1"),
        "тег без буквы v"
    );
    assert_eq!(release_version(&release_json("v1.2", &[])).as_deref(), Ok("1.2"));
    assert_eq!(release_version(&release_json("v1.2.3.4", &[])).as_deref(), Ok("1.2.3.4"));
    // берётся первый тег в ответе — тег самого выпуска стоит раньше описания и файлов
    assert_eq!(
        release_version(r#"{"tag_name":"v1.0.0","assets":[{"tag_name":"v2.0.0"}]}"#).as_deref(),
        Ok("1.0.0")
    );
}

#[test]
fn release_version_rejects_missing_or_bad_tag() {
    // тега нет
    for j in [
        "",
        "{}",
        r#"{"name":"v1.0.0"}"#,
        r#"{"tag_name":null}"#,
        r#"{"message":"Not Found"}"#,
        "<html>502</html>",
    ] {
        let e = release_version(j).expect_err(j);
        assert!(!e.is_empty(), "у ошибки есть текст для пользователя");
    }
    // тег есть, но это не номер версии
    for tag in [
        "latest",
        "",
        "v",
        "v1.x",
        "1.2.3.4.5",
        "v1..2",
        "release-1.0",
        "v-1.0",
        "1,0",
        "v1.0-rc1",
        "1.0.0 beta",
        "../../x",
    ] {
        assert!(release_version(&release_json(tag, &[])).is_err(), "тег «{tag}»");
    }
}

#[test]
fn release_files_both_present() {
    let (exe, sig) = (format!("{DL}/v0.9.0/HoraSetup.exe"), format!("{DL}/v0.9.0/HoraSetup.exe.sig"));
    let want = Release {
        version: "0.9.0".into(),
        exe_url: exe.clone(),
        sig_url: sig.clone(),
        page: "https://github.com/dark-knight-soul/hora/releases/tag/v0.9.0".into(),
    };
    assert_eq!(
        release_files(&release_json("v0.9.0", &[&exe, &sig]), "0.9.0".into()),
        Ok(want.clone())
    );
    // порядок файлов в ответе не важен, посторонние файлы выпуска не мешают
    let zip = format!("{DL}/v0.9.0/Hora-portable.zip");
    assert_eq!(
        release_files(&release_json("v0.9.0", &[&zip, &sig, &exe]), "0.9.0".into()),
        Ok(want.clone())
    );
    // и весь путь от текста ответа до найденного выпуска
    assert_eq!(release_from_json(&release_json("v0.9.0", &[&exe, &sig])), Some(want));
}

#[test]
fn release_files_need_signature_and_installer() {
    let (exe, sig) = (format!("{DL}/v0.9.0/HoraSetup.exe"), format!("{DL}/v0.9.0/HoraSetup.exe.sig"));
    let files = |urls: &[&str]| release_files(&release_json("v0.9.0", urls), "0.9.0".into());
    let e = files(&[&exe]).expect_err("установщик без подписи — не обновление");
    assert!(!e.is_empty());
    assert!(files(&[&sig]).is_err(), "подпись без установщика");
    assert!(files(&[]).is_err(), "файлов нет");
    assert!(release_files("{}", "0.9.0".into()).is_err());
    // файлы с похожими именами — не установщик и не его подпись
    for name in [
        "OtherHoraSetup.exe",
        "HoraSetup.exe.bak",
        "horasetup.exe",
        "HoraSetup.exe?x=1",
        "HoraSetup.exe/",
        "HoraSetup.zip",
    ] {
        assert!(files(&[&format!("{DL}/v0.9.0/{name}"), &sig]).is_err(), "{name}");
    }
    for name in [
        "HoraSetup.exe.sig.txt",
        "HoraSetup.sig",
        "OtherHoraSetup.exe.sig",
        "HoraSetup.exe.SIG",
    ] {
        assert!(files(&[&exe, &format!("{DL}/v0.9.0/{name}")]).is_err(), "{name}");
    }
    // без подписи выпуск не находится и «сквозным» разбором
    assert_eq!(release_from_json(&release_json("v0.9.0", &[&exe])), None);
    assert_eq!(release_from_json(&release_json("мусор", &[&exe, &sig])), None);
}

#[test]
fn release_files_ignore_foreign_hosts() {
    let (exe, sig) = (format!("{DL}/v0.9.0/HoraSetup.exe"), format!("{DL}/v0.9.0/HoraSetup.exe.sig"));
    let files = |urls: &[&str]| release_files(&release_json("v0.9.0", urls), "0.9.0".into());
    // чужой сайт, чужой репозиторий, сайт с похожим именем, незащищённый http — всё мимо
    for base in [
        "https://evil.example",
        "https://evil.example/dark-knight-soul/hora/releases/download/v0.9.0",
        "https://github.com/someone-else/hora/releases/download/v0.9.0",
        "https://github.com/dark-knight-soul/hora-evil/releases/download/v0.9.0",
        "https://github.com.evil.example/dark-knight-soul/hora/releases/download/v0.9.0",
        "https://github.com@evil.example/dark-knight-soul/hora/releases/download/v0.9.0",
        "http://github.com/dark-knight-soul/hora/releases/download/v0.9.0",
        "HTTPS://GITHUB.COM/dark-knight-soul/hora/releases/download/v0.9.0",
        " https://github.com/dark-knight-soul/hora/releases/download/v0.9.0",
    ] {
        let (bad_exe, bad_sig) = (format!("{base}/HoraSetup.exe"), format!("{base}/HoraSetup.exe.sig"));
        assert!(files(&[&bad_exe, &sig]).is_err(), "установщик с {base}");
        assert!(files(&[&exe, &bad_sig]).is_err(), "подпись с {base}");
        assert!(files(&[&bad_exe, &bad_sig]).is_err(), "оба файла с {base}");
        // чужие ссылки рядом с настоящими не мешают и не подменяют их — даже если стоят первыми
        let got = files(&[&bad_exe, &bad_sig, &exe, &sig]).expect("настоящие файлы на месте");
        assert_eq!((got.exe_url, got.sig_url), (exe.clone(), sig.clone()), "{base}");
    }
}

#[test]
fn newer_with_different_lengths() {
    // недостающие числа считаются нулями
    assert!(newer("1.0.1", "1.0") && !newer("1.0", "1.0.1"));
    assert!(newer("1", "0.9.9") && !newer("0.9.9", "1"));
    assert!(newer("1.0.0.1", "1") && !newer("1", "1.0.0.1"));
    assert!(newer("2", "1.9.9.9") && !newer("1.9.9.9", "2"));
    assert!(newer("0.9.1", "0.9") && newer("0.10", "0.9.5"));
    // одна и та же версия, записанная по-разному, — не новее ни в одну сторону
    for (a, b) in [
        ("1", "1.0.0.0"),
        ("1.0", "1.0.0"),
        ("0.8", "0.8.0"),
        ("v1.2", "1.2.0"),
        ("1.01", "1.1"),
    ] {
        assert!(!newer(a, b) && !newer(b, a), "{a} и {b}");
    }
    // сравниваются числа, а не буквы: 10 больше 9
    assert!(newer("1.10", "1.9.9") && !newer("1.9.9", "1.10"));
    // буква v и пробелы по краям не мешают
    assert!(newer("v2", "v1.5") && newer(" 1.1 ", "1.0"));
    // больше четырёх чисел или мусор — не версия: такое никогда не «новее» и ничем не «старее»
    for bad in ["1.2.3.4.5", "", "abc", "1.x", "1..2", "1.0-rc1", "-1.0", "1.0.", ".1"] {
        assert!(!newer(bad, "0.0.1"), "«{bad}» слева");
        assert!(!newer("99.0", bad), "«{bad}» справа");
    }
}

#[test]
fn version_parsing() {
    assert_eq!(parse_version("0.8.0"), Some(vec![0, 8, 0]));
    assert_eq!(parse_version("v12"), Some(vec![12]));
    assert_eq!(parse_version(" 1.2.3.4\n"), Some(vec![1, 2, 3, 4]));
    assert_eq!(parse_version("1.2.3.4.5"), None);
    assert_eq!(parse_version("4294967296.0"), None, "число не влезает в 32 бита");
    // версия самой программы — правильный номер, иначе ни одно обновление не нашлось бы
    assert!(parse_version(env!("CARGO_PKG_VERSION")).is_some());
    assert_eq!(own_v4(), v4(env!("CARGO_PKG_VERSION")));
    assert!(own_v4().is_some());
    assert!(!newer(env!("CARGO_PKG_VERSION"), env!("CARGO_PKG_VERSION")));
}

#[test]
fn signature_file_name() {
    // «.sig» дописывается к полному имени: точки в номере версии — не расширение
    assert_eq!(
        sig_path(Path::new(r"C:\data\update\Hora-1.2.3.exe")),
        Path::new(r"C:\data\update\Hora-1.2.3.exe.sig")
    );
    assert_eq!(sig_path(Path::new("HoraSetup.exe")), Path::new("HoraSetup.exe.sig"));
}

// ---------------- помощники новых тестов ----------------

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

/// Пара ключей ECDSA P-256 на один тест. Закрытого ключа выпусков у тестов нет (и быть не должно),
/// поэтому путь «подписанный файл → проверка → замена» проходим со своим ключом: проверка та же
/// самая (verify_with), только открытый ключ передаём свой.
struct TestKey(windows_sys::Win32::Security::Cryptography::BCRYPT_KEY_HANDLE);

impl TestKey {
    fn new() -> Self {
        use windows_sys::Win32::Security::Cryptography::*;
        let mut key: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
        // SAFETY: key — наша переменная, Windows запишет в неё описатель только при успехе (код 0),
        // а успех проверяем сразу. Готовый описатель алгоритма постоянный.
        unsafe {
            assert_eq!(BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut key, 256, 0), 0);
            assert_eq!(BCryptFinalizeKeyPair(key, 0), 0);
        }
        TestKey(key)
    }

    /// Открытый ключ в том же виде, что PUBKEY.
    fn public(&self) -> [u8; 72] {
        use windows_sys::Win32::Security::Cryptography::*;
        let (mut out, mut n) = ([0u8; 72], 0u32);
        // SAFETY: ключ жив, пока жив self; out — наш буфер, его длина названа настоящая (72),
        // больше Windows не запишет; n — наша переменная.
        let r = unsafe { BCryptExportKey(self.0, std::ptr::null_mut(), BCRYPT_ECCPUBLIC_BLOB, out.as_mut_ptr(), 72, &mut n, 0) };
        assert_eq!((r, n), (0, 72));
        out
    }

    /// Подпись данных: 64 байта, как делает tools\sign-release.ps1.
    fn sign(&self, data: &[u8]) -> Vec<u8> {
        use windows_sys::Win32::Security::Cryptography::*;
        let (mut hash, mut sig, mut n) = ([0u8; 32], [0u8; 64], 0u32);
        // SAFETY: все указатели — на наши буферы с настоящими длинами (данные теста малы и в u32
        // помещаются); ключ жив, пока жив self.
        unsafe {
            let hashed = BCryptHash(
                BCRYPT_SHA256_ALG_HANDLE,
                std::ptr::null(),
                0,
                data.as_ptr(),
                data.len() as u32,
                hash.as_mut_ptr(),
                32,
            );
            assert_eq!(hashed, 0);
            let signed = BCryptSignHash(self.0, std::ptr::null(), hash.as_ptr(), 32, sig.as_mut_ptr(), 64, &mut n, 0);
            assert_eq!((signed, n), (0, 64));
        }
        sig.to_vec()
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        // SAFETY: ключ создан в new и уничтожается ровно один раз
        unsafe { windows_sys::Win32::Security::Cryptography::BCryptDestroyKey(self.0) };
    }
}

/// «Программа» с номером версии внутри и приметным хвостом, чтобы отличать одну от другой.
fn exe_bytes(ver: [u32; 4], mark: &str) -> Vec<u8> {
    let mut d = fake_exe(ver[0] << 16 | ver[1], ver[2] << 16 | ver[3]);
    d.extend(mark.as_bytes());
    d
}

/// Положить в папку файл и его подпись этим ключом.
fn signed(dir: &Path, name: &str, data: &[u8], key: &TestKey) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let exe = dir.join(name);
    std::fs::write(&exe, data).unwrap();
    std::fs::write(sig_path(&exe), key.sign(data)).unwrap();
    exe
}

/// Ошибка «подпись не сходится» (на любом языке интерфейса)?
fn is_bad_signature(r: &Result<Verified, String>) -> bool {
    matches!(r, Err(e) if e.contains("подпись") || e.contains("signature"))
}

/// Ошибка «не та версия» (на любом языке интерфейса)?
fn is_wrong_version(r: &Result<Verified, String>) -> bool {
    matches!(r, Err(e) if e.contains("версия") || e.contains("version"))
}

/// Версия «нашей» программы в тестах замены.
const OWN: [u32; 4] = [0, 9, 0, 0];

// ---------------- разбор JSON: кавычки и обратные черты ----------------

#[test]
fn json_strings_with_escapes() {
    // кавычка внутри значения строку не обрывает
    assert_eq!(json_values(r#"{"name":"Hora \"beta\" 2"}"#, "name"), ["Hora \"beta\" 2"]);
    // обратная черта перед закрывающей кавычкой — это черта, а не «экранированная кавычка»
    assert_eq!(json_values(r#"{"a":"x\\","tag_name":"v1.0.0"}"#, "a"), ["x\\"]);
    assert_eq!(json_values(r#"{"a":"x\\","tag_name":"v1.0.0"}"#, "tag_name"), ["v1.0.0"]);
    assert_eq!(json_values(r#"{"a":"x\\\"y","b":"z"}"#, "a"), ["x\\\"y"]);
    assert_eq!(json_values(r#"{"a":"x\\\"y","b":"z"}"#, "b"), ["z"]);
    // переводы строк, табуляция и буквы по номеру
    assert_eq!(json_values(r#"{"a":"1\n2\t3\r4"}"#, "a"), ["1\n2\t3\r4"]);
    assert_eq!(json_values(r#"{"a":"Aя"}"#, "a"), ["Aя"]);
    assert_eq!(json_values(r#"{"a":"😀!"}"#, "a"), ["😀!"]);
    // кириллица и эмодзи как есть
    assert_eq!(json_values(r#"{"a":"обои 😀 \"так\""}"#, "a"), ["обои 😀 \"так\""]);
    // кривые записи не роняют разбор, и следующие ключи находятся
    for j in [
        r#"{"a":"\ud83d","b":"z"}"#,
        r#"{"a":"\ud83dA","b":"z"}"#,
        r#"{"a":"\uZZZZ","b":"z"}"#,
        r#"{"a":"\u+041","b":"z"}"#,
        r#"{"a":"\q\я","b":"z"}"#,
    ] {
        assert_eq!(json_values(j, "a").len(), 1, "{j}");
        assert_eq!(json_values(j, "b"), ["z"], "{j}");
    }
    // ключ, записанный через «\u», — тот же ключ
    assert_eq!(json_values(r#"{"tag_name":"v1.0.0"}"#, "tag_name"), ["v1.0.0"]);
    // оборвано посреди строки или сразу после обратной черты — значения нет
    for j in [r#"{"a":"x\"#, r#"{"a":"x\""#, r#"{"a":"x\u00"#, r#"{"a"#, r#"{"a":"x","b":"y"#] {
        assert!(json_values(j, "b").is_empty(), "{j}");
    }
    assert_eq!(json_values(r#"{"a":"x","b":"y"#, "a"), ["x"], "то, что до обрыва, прочитано");
}

#[test]
fn json_key_word_inside_values_is_not_a_key() {
    // слово-ключ как значение, как элемент списка и внутри чужого текста
    let j = r#"{"list":["tag_name","v9.9.9"],"note":"tag_name","tag_name":"v1.0.0"}"#;
    assert_eq!(json_values(j, "tag_name"), ["v1.0.0"]);
    // Раньше разбор искал подстроку "tag_name" — и ключ с кавычкой в имени принимал за неё:
    // в тексте ответа его конец выглядит как «"tag_name":».
    let j = r#"{"\"tag_name":"v9.9.9","tag_name":"v1.0.0"}"#;
    assert_eq!(json_values(j, "tag_name"), ["v1.0.0"], "ключ с кавычкой в имени — другой ключ");
    assert_eq!(release_version(j).as_deref(), Ok("1.0.0"));
    let j = r#"{"body":"see \"tag_name","x":"v9.9.9","tag_name":"v1.0.0"}"#;
    assert_eq!(json_values(j, "tag_name"), ["v1.0.0"]);
}

#[test]
fn release_version_takes_only_digits_and_dots() {
    // пробелы, переводы строк и «+» parse_version простил бы — а версия идёт в имя файла и в адрес
    for tag in [" v1.0", "v1.0 ", "v 1.0", "v1.0\\n", "v1.0\\t", "v+1.0", "v1.+2", "1.0\\u0000"] {
        assert!(release_version(&release_json(tag, &[])).is_err(), "тег «{tag}»");
    }
    assert_eq!(release_version(&release_json("vv1.2", &[])).as_deref(), Ok("1.2"));
}

// ---------------- файлы выпуска привязаны к его тегу ----------------

#[test]
fn release_files_only_from_this_release_folder() {
    let (exe, sig) = (format!("{DL}/v0.9.0/HoraSetup.exe"), format!("{DL}/v0.9.0/HoraSetup.exe.sig"));
    let files = |urls: &[&str]| release_files(&release_json("v0.9.0", urls), "0.9.0".into());
    assert!(files(&[&exe, &sig]).is_ok());
    // файлы другого выпуска того же репозитория (например, старого, с известной ошибкой)
    for other in [
        "v0.8.0",
        "v0.9.1",
        "v0.9",
        "v0.9.0.0",
        "v0.9.00",
        "V0.9.0",
        "latest",
        "v0.9.0-rc1",
        "vv0.9.0",
    ] {
        let (old_exe, old_sig) = (format!("{DL}/{other}/HoraSetup.exe"), format!("{DL}/{other}/HoraSetup.exe.sig"));
        assert!(files(&[&old_exe, &old_sig]).is_err(), "оба файла из {other}");
        assert!(files(&[&old_exe, &sig]).is_err(), "установщик из {other}");
        assert!(files(&[&exe, &old_sig]).is_err(), "подпись из {other}");
        // рядом с настоящими чужие не мешают и не подменяют их
        let got = files(&[&old_exe, &old_sig, &exe, &sig]).expect("настоящие файлы на месте");
        assert_eq!((got.exe_url, got.sig_url), (exe.clone(), sig.clone()), "{other}");
    }
    // вложенная папка, выход «наверх», хвост после имени, лишняя черта
    for path in [
        "v0.9.0/sub/HoraSetup.exe",
        "v0.9.0/../v0.8.0/HoraSetup.exe",
        "v0.8.0/v0.9.0/HoraSetup.exe",
        "v0.9.0//HoraSetup.exe",
        "v0.9.0/HoraSetup.exe#x",
        "v0.9.0/HoraSetup.exe%00",
        "/v0.9.0/HoraSetup.exe",
    ] {
        let (bad_exe, bad_sig) = (format!("{DL}/{path}"), format!("{DL}/{path}.sig"));
        assert!(files(&[&bad_exe, &bad_sig]).is_err(), "{path}");
        assert!(files(&[&bad_exe, &sig]).is_err(), "{path}");
    }
}

#[test]
fn release_files_follow_tag_with_or_without_v() {
    // тег без буквы v — и папка загрузок без неё
    let (exe, sig) = (format!("{DL}/0.9.0/HoraSetup.exe"), format!("{DL}/0.9.0/HoraSetup.exe.sig"));
    let got = release_from_json(&release_json("0.9.0", &[&exe, &sig])).expect("выпуск с тегом без v");
    assert_eq!((got.version.as_str(), got.exe_url, got.sig_url), ("0.9.0", exe.clone(), sig));
    // установщик и подпись — из одной папки: «v0.9.0» и «0.9.0» — разные теги
    let sig_v = format!("{DL}/v0.9.0/HoraSetup.exe.sig");
    assert!(release_files(&release_json("0.9.0", &[&exe, &sig_v]), "0.9.0".into()).is_err());
}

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

// ---------------- подпись и версия ----------------

#[test]
fn signature_check_with_a_test_key_is_the_real_check() {
    let (key, other) = (TestKey::new(), TestKey::new());
    let data = b"a file signed in a test";
    let sig = key.sign(data);
    assert!(verify_with(&key.public(), data, &sig));
    assert!(!verify_with(&key.public(), b"a file signed in a tesT", &sig), "изменённый файл");
    assert!(!verify_with(&other.public(), data, &sig), "чужой ключ");
    assert!(!verify_with(&key.public(), data, &other.sign(data)), "подпись чужим ключом");
    assert!(!verify_with(&key.public(), data, &sig[..63]), "обрезанная подпись");
    assert!(!verify_with(&key.public(), data, &[]), "пустая подпись");
    // программа проверяет ключом выпусков: подпись тестовым ключом для неё чужая
    assert!(!verify(data, &sig));
    // и наоборот: настоящая подпись выпусков проходит только с ключом выпусков
    assert!(verify_with(&PUBKEY, b"hora update test", &REAL_SIG));
    assert!(!verify_with(&key.public(), b"hora update test", &REAL_SIG));
    assert_ne!(key.public(), PUBKEY);
}

#[test]
fn lock_verified_accepts_only_signed_file_with_version() {
    let dir = Tmp::new("verified");
    let (key, other) = (TestKey::new(), TestKey::new());
    let good = exe_bytes([1, 2, 3, 0], "good");
    let exe = signed(&dir, "Hora-1.2.3.exe", &good, &key);
    let v = lock_verified_with(&exe, &key.public()).expect("подписанный файл с версией");
    assert_eq!((v.version, &v.data), ([1, 2, 3, 0], &good));
    // замок действует: пока проверенный файл у нас, его не переписать
    assert!(std::fs::write(&exe, b"evil").is_err());
    drop(v);
    // программа проверяет ключом выпусков — подпись тестовым ключом для неё чужая
    assert!(is_bad_signature(&lock_verified(&exe)));
    // файл изменили после подписи
    let mut changed = good.clone();
    *changed.last_mut().unwrap() ^= 1;
    std::fs::write(&exe, &changed).unwrap();
    assert!(is_bad_signature(&lock_verified_with(&exe, &key.public())));
    // подпись сделана другим ключом
    std::fs::write(&exe, &good).unwrap();
    std::fs::write(sig_path(&exe), other.sign(&good)).unwrap();
    assert!(is_bad_signature(&lock_verified_with(&exe, &key.public())));
    // подпись обрезана, пуста, её нет
    std::fs::write(sig_path(&exe), &key.sign(&good)[..63]).unwrap();
    assert!(is_bad_signature(&lock_verified_with(&exe, &key.public())));
    std::fs::write(sig_path(&exe), b"").unwrap();
    assert!(is_bad_signature(&lock_verified_with(&exe, &key.public())));
    std::fs::remove_file(sig_path(&exe)).unwrap();
    assert!(is_bad_signature(&lock_verified_with(&exe, &key.public())));
    // подпись верна, но номера версии внутри нет — не обновление
    let plain = signed(&dir, "Hora-0.0.0.exe", b"signed, but not a program", &key);
    assert!(is_wrong_version(&lock_verified_with(&plain, &key.public())));
    // самого файла нет
    assert!(lock_verified_with(&dir.join("Hora-7.7.7.exe"), &key.public()).is_err());
}

#[test]
fn real_signature_without_version_is_not_an_update() {
    // настоящая подпись выпусков (ключ выпусков, без подмены): подпись сходится, но внутри нет
    // номера версии — отказ именно по версии, а не по подписи
    let dir = Tmp::new("real-sig");
    let exe = dir.join("Hora-1.0.0.exe");
    std::fs::write(&exe, b"hora update test").unwrap();
    std::fs::write(sig_path(&exe), REAL_SIG).unwrap();
    assert!(is_wrong_version(&lock_verified(&exe)));
    assert!(start(&exe).is_err(), "и запускать такой файл нельзя");
    // тот же файл с одной изменённой буквой — уже отказ по подписи
    std::fs::write(&exe, b"hora update tesT").unwrap();
    assert!(is_bad_signature(&lock_verified(&exe)));
}

// «Чужая версия»: подпись настоящая, но внутри не та версия, которую объявили.
#[test]
fn signed_file_of_another_version_is_rejected() {
    let dir = Tmp::new("other-version");
    let key = TestKey::new();
    // настоящий подписанный, но старый установщик выдают за версию 0.9.0
    let exe = signed(&dir, "Hora-0.9.0.exe", &exe_bytes([0, 8, 0, 0], "old release"), &key);
    let check = |declared: Option<[u32; 4]>| with_version(lock_verified_with(&exe, &key.public()).unwrap(), declared);
    assert!(is_wrong_version(&check(v4("0.9.0"))), "скачивание: объявлена 0.9.0");
    assert!(is_wrong_version(&check(v4("0.8.1"))));
    assert!(is_wrong_version(&check(v4("0.7.9"))));
    assert!(is_wrong_version(&check(None)), "объявленную версию не разобрать");
    assert!(check(v4("0.8.0")).is_ok());
    assert!(check(v4("v0.8")).is_ok(), "та же версия, записанная короче");
    // помощник обновления: свой файл должен быть ровно своей версии
    assert!(lock_own_at(&exe, Some([0, 8, 0, 0]), &key.public()).is_ok());
    for own in [[0, 9, 0, 0], [0, 7, 0, 0], [0, 8, 0, 1], [8, 0, 0, 0]] {
        assert!(is_wrong_version(&lock_own_at(&exe, Some(own), &key.public())), "{own:?}");
    }
    assert!(is_wrong_version(&lock_own_at(&exe, None, &key.public())));
    // с ключом выпусков до версии дело не доходит: подпись чужая
    assert!(is_bad_signature(&lock_own_at(&exe, Some([0, 8, 0, 0]), &PUBKEY)));
}

// «Откат»: подписанный файл старее (или не новее) того, что уже работает.
#[test]
fn start_takes_only_newer_version() {
    let dir = Tmp::new("rollback-start");
    let key = TestKey::new();
    let exe = signed(&dir, "Hora-0.9.0.exe", &exe_bytes([0, 9, 0, 0], "release"), &key);
    let check = |cur: Option<[u32; 4]>| newer_than(lock_verified_with(&exe, &key.public()).unwrap(), cur);
    assert!(check(v4("0.8.9")).is_ok());
    assert!(check(v4("0.8")).is_ok());
    assert!(is_wrong_version(&check(v4("0.9.0"))), "та же версия — не обновление");
    assert!(is_wrong_version(&check(v4("0.9.1"))), "работает версия новее");
    assert!(is_wrong_version(&check(v4("1.0"))));
    assert!(is_wrong_version(&check(None)), "свою версию не разобрать — не ставим ничего");
}

// ---------------- замена с правами администратора: apply_checked ----------------

/// Папка «установки для всех» с прежней программой и скачанное обновление версии OWN, подписанное
/// ключом теста. Возвращает (Hora.exe в «папке установки», файл обновления, его содержимое).
fn apply_stage(dir: &Path, key: &TestKey, installed: &[u8]) -> (PathBuf, PathBuf, Vec<u8>) {
    let pf = dir.join("Program Files").join("Hora");
    std::fs::create_dir_all(&pf).unwrap();
    let target = pf.join("Hora.exe");
    std::fs::write(&target, installed).unwrap();
    let new = exe_bytes(OWN, "new release");
    let exe = signed(&dir.join("update"), "Hora-0.9.0.exe", &new, key);
    (target, exe, new)
}

#[test]
fn apply_installs_exactly_the_verified_bytes() {
    let dir = Tmp::new("apply-ok");
    let key = TestKey::new();
    let old = exe_bytes([0, 8, 0, 0], "old release");
    let (target, exe, new) = apply_stage(&dir, &key, &old);
    let code = apply_checked(|| lock_own_at(&exe, Some(OWN), &key.public()), Some(OWN), &target, QUICK);
    assert_eq!(code, APPLY_OK);
    assert_eq!(std::fs::read(&target).unwrap(), new);
    assert_eq!(names(target.parent().unwrap()), ["Hora.exe"]);
    // та же версия поверх себя — не откат (так чинят испорченную установку)
    let code = apply_checked(|| lock_own_at(&exe, Some(OWN), &key.public()), Some(OWN), &target, QUICK);
    assert_eq!(code, APPLY_OK);
    // прежний файл, из которого версию не прочитать, замене не мешает
    std::fs::write(&target, b"broken").unwrap();
    let code = apply_checked(|| lock_own_at(&exe, Some(OWN), &key.public()), Some(OWN), &target, QUICK);
    assert_eq!((code, std::fs::read(&target).unwrap()), (APPLY_OK, new));
}

#[test]
fn apply_refuses_file_that_fails_the_check() {
    let dir = Tmp::new("apply-unverified");
    let (key, other) = (TestKey::new(), TestKey::new());
    let old = exe_bytes([0, 8, 0, 0], "old release");
    let (target, exe, new) = apply_stage(&dir, &key, &old);
    let pk = key.public();
    let refused = |what: &str, own: Option<[u32; 4]>, pubkey: &[u8; 72]| {
        let code = apply_checked(|| lock_own_at(&exe, own, pubkey), own, &target, QUICK);
        assert_eq!(code, APPLY_NOT_VERIFIED, "{what}");
        assert_eq!(std::fs::read(&target).unwrap(), old, "{what}: прежняя программа цела");
        assert_eq!(names(target.parent().unwrap()), ["Hora.exe"], "{what}: рядом ничего не появилось");
    };
    // подпись проверяется ключом выпусков: файл, подписанный кем-то другим, не ставится
    refused("ключ выпусков", Some(OWN), &PUBKEY);
    refused("чужой ключ", Some(OWN), &other.public());
    // чужая версия: подпись верна, но это не тот файл, что сейчас работает
    refused("версия старее", Some([0, 9, 1, 0]), &pk);
    refused("версия новее", Some([0, 8, 0, 0]), &pk);
    refused("своя версия неизвестна", None, &pk);
    // файл подменили после подписи
    let mut evil = new.clone();
    evil.extend(b" + evil");
    std::fs::write(&exe, &evil).unwrap();
    refused("изменённый файл", Some(OWN), &pk);
    // подпись испорчена, подписи нет
    std::fs::write(&exe, &new).unwrap();
    std::fs::write(sig_path(&exe), [0u8; 64]).unwrap();
    refused("подпись из нулей", Some(OWN), &pk);
    std::fs::remove_file(sig_path(&exe)).unwrap();
    refused("подписи нет", Some(OWN), &pk);
    // файла обновления нет
    std::fs::remove_file(&exe).unwrap();
    refused("файла нет", Some(OWN), &pk);
}

#[test]
fn apply_refuses_downgrade() {
    let dir = Tmp::new("apply-rollback");
    let key = TestKey::new();
    // в папке установки уже стоит версия новее той, что пришла «обновлением»
    for installed in [[0, 9, 0, 1], [0, 9, 1, 0], [0, 10, 0, 0], [1, 0, 0, 0]] {
        let newer = exe_bytes(installed, "already installed");
        let (target, exe, _) = apply_stage(&dir, &key, &newer);
        let code = apply_checked(|| lock_own_at(&exe, Some(OWN), &key.public()), Some(OWN), &target, QUICK);
        assert_eq!(code, APPLY_DOWNGRADE, "{installed:?}");
        assert_eq!(std::fs::read(&target).unwrap(), newer, "{installed:?}: установленная версия цела");
        assert_eq!(names(target.parent().unwrap()), ["Hora.exe"]);
    }
    let old = exe_bytes([0, 8, 9, 9], "older");
    let (target, _, _) = apply_stage(&dir, &key, &old);
    assert!(installed_is_newer(&target, Some([0, 8, 9, 8])));
    assert!(!installed_is_newer(&target, Some([0, 8, 9, 9])));
    assert!(!installed_is_newer(&target, Some([0, 9, 0, 0])));
    assert!(!installed_is_newer(&target, None));
    assert!(!installed_is_newer(&dir.join("нет файла.exe"), Some(OWN)));
}

#[test]
fn apply_reports_what_went_wrong_by_code() {
    let dir = Tmp::new("apply-codes");
    let key = TestKey::new();
    let old = exe_bytes([0, 8, 0, 0], "old release");
    let (target, exe, new) = apply_stage(&dir, &key, &old);
    let apply = |target: &Path| apply_checked(|| lock_own_at(&exe, Some(OWN), &key.public()), Some(OWN), target, QUICK);
    // в папке установки нет Hora.exe: ставить «с нуля» помощник обновления не должен,
    // и файл обновления он при этом даже не открывает
    let asked = std::cell::Cell::new(false);
    let no_target = dir.join("Program Files").join("Hora").join("Нет.exe");
    let code = apply_checked(
        || {
            asked.set(true);
            lock_own_at(&exe, Some(OWN), &key.public())
        },
        Some(OWN),
        &no_target,
        QUICK,
    );
    assert_eq!((code, asked.get()), (APPLY_NO_TARGET, false));
    assert!(!no_target.exists());
    // программа ещё не закрылась (или её держит другой пользователь) — файл занят
    let busy = lock_file(&target).unwrap();
    assert_eq!(apply(&target), APPLY_BUSY);
    assert_eq!(std::fs::read(&target).unwrap(), old);
    assert_eq!(names(target.parent().unwrap()), ["Hora.exe"]);
    drop(busy);
    // рядом не записать временную копию
    std::fs::create_dir(new_path(&target)).unwrap();
    assert_eq!(apply(&target), APPLY_NOT_WRITTEN);
    assert_eq!(std::fs::read(&target).unwrap(), old);
    std::fs::remove_dir(new_path(&target)).unwrap();
    // хвост от прошлой неудачи замене не мешает
    std::fs::write(new_path(&target), b"tail").unwrap();
    assert_eq!(apply(&target), APPLY_OK);
    assert_eq!(std::fs::read(&target).unwrap(), new);
    assert_eq!(names(target.parent().unwrap()), ["Hora.exe"]);
    // у каждого кода есть объяснение для журнала, и они разные
    let codes = [
        APPLY_NO_DIR,
        APPLY_NO_TARGET,
        APPLY_NOT_WRITTEN,
        APPLY_NOT_VERIFIED,
        APPLY_DOWNGRADE,
        APPLY_BUSY,
    ];
    let mut texts: Vec<&str> = codes.iter().map(|c| apply_code_text(*c as u32)).collect();
    assert!(texts.iter().all(|t| *t != apply_code_text(999)), "{texts:?}");
    texts.sort();
    texts.dedup();
    assert_eq!(texts.len(), codes.len());
    assert!(
        !codes.contains(&APPLY_OK) && !codes.contains(&1),
        "1 — общий код неудачи, 0 — успех"
    );
}

// Подмена файла между проверкой и копированием: под замком проверенный файл нельзя ни переписать,
// ни удалить, ни переименовать, ни подложить на его имя другой.
#[test]
fn verified_file_cannot_be_swapped_before_copy() {
    let dir = Tmp::new("apply-swap");
    let key = TestKey::new();
    let old = exe_bytes([0, 8, 0, 0], "old release");
    let (target, exe, new) = apply_stage(&dir, &key, &old);
    let evil = dir.join("update").join("evil.exe");
    std::fs::write(&evil, b"evil program").unwrap();
    let v = lock_own_at(&exe, Some(OWN), &key.public()).unwrap();
    assert!(std::fs::write(&exe, b"evil program").is_err(), "переписать");
    assert!(std::fs::OpenOptions::new().append(true).open(&exe).is_err(), "дописать");
    assert!(
        std::fs::OpenOptions::new().write(true).truncate(true).open(&exe).is_err(),
        "обнулить"
    );
    assert!(std::fs::remove_file(&exe).is_err(), "удалить");
    assert!(
        std::fs::rename(&exe, dir.join("update").join("moved.exe")).is_err(),
        "переименовать"
    );
    assert!(std::fs::rename(&evil, &exe).is_err(), "подложить другой файл на это имя");
    assert!(std::fs::copy(&evil, &exe).is_err(), "скопировать поверх");
    assert!(
        std::fs::rename(dir.join("update"), dir.join("update2")).is_err(),
        "переименовать папку"
    );
    // Подпись рядом замком не закрыта — но она уже прочитана и проверена, её подмена ничего не даёт.
    std::fs::write(sig_path(&exe), [0u8; 64]).unwrap();
    assert_eq!(apply_checked(move || Ok(v), Some(OWN), &target, QUICK), APPLY_OK);
    assert_eq!(std::fs::read(&target).unwrap(), new);
    // замок отпущен — файл снова обычный
    assert!(std::fs::remove_file(&exe).is_ok());
}

// Замок запрещает ОТКРЫВАТЬ файл на запись. А если программа успела до замка отобразить файл в
// память на запись (и закрыть его)? Тогда она могла бы менять содержимое и «под замком». На NTFS
// Windows в таком случае замок просто не даёт — это отказ, а не подмена. На случай диска, где
// такой строгости нет, на место программы пишутся байты, на которых проверена подпись, а не то,
// что лежит в файле к моменту копирования. Тест проходит при любом из двух исходов.
#[test]
fn bytes_changed_behind_the_lock_are_not_installed() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Memory::*;
    let dir = Tmp::new("apply-mapped");
    let key = TestKey::new();
    let old = exe_bytes([0, 8, 0, 0], "old release");
    let (target, exe, new) = apply_stage(&dir, &key, &old);
    // «чужая программа»: отображает файл в память на запись и закрывает сам файл
    let file = std::fs::OpenOptions::new().read(true).write(true).open(&exe).unwrap();
    // SAFETY: описатель файла жив на время вызова; остальные параметры — «весь файл, без имени».
    let map = unsafe { CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READWRITE, 0, 0, std::ptr::null()) };
    assert!(!map.is_null());
    // SAFETY: map — только что созданное отображение; просим весь файл на запись.
    let view = unsafe { MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0) };
    assert!(!view.Value.is_null());
    drop(file);
    match lock_own_at(&exe, Some(OWN), &key.public()) {
        // Windows сама не дала взять замок, пока файл отображён, — тогда и подменять нечего:
        // без замка нет проверки, а без проверки нет установки
        Err(_) => {
            let code = apply_checked(|| lock_own_at(&exe, Some(OWN), &key.public()), Some(OWN), &target, QUICK);
            assert_eq!(code, APPLY_NOT_VERIFIED);
            assert_eq!(std::fs::read(&target).unwrap(), old, "прежняя программа цела");
        }
        Ok(v) => {
            // SAFETY: отображение покрывает весь файл длиной new.len() байт (она больше нуля),
            // пишем в его последний байт; отображение ещё не снято.
            unsafe { *(view.Value as *mut u8).add(new.len() - 1) ^= 0xFF };
            assert_eq!(apply_checked(move || Ok(v), Some(OWN), &target, QUICK), APPLY_OK);
            assert_eq!(std::fs::read(&target).unwrap(), new, "установлено то, что проверено");
        }
    }
    // SAFETY: отображение и его описатель созданы выше и освобождаются ровно один раз
    unsafe {
        UnmapViewOfFile(view);
        windows_sys::Win32::Foundation::CloseHandle(map);
    }
}

// ---------------- шаги помощника обновления: coordinate ----------------

/// «Внешний мир» помощника обновления для тестов: папки — временные, вместо запроса прав,
/// реестра и запуска программы — запись «что сделали» и заранее заданный ответ.
struct Fake {
    /// файл новой версии (то, чем заменяют программу)
    own: PathBuf,
    dir_all: Option<PathBuf>,
    dir_user: Option<PathBuf>,
    lock_error: Option<&'static str>,
    elevated: Option<u32>,
    replace_error: Option<&'static str>,
    register_error: Option<&'static str>,
    launch_error: Option<&'static str>,
    steps: std::cell::RefCell<Vec<&'static str>>,
    logs: std::cell::RefCell<Vec<String>>,
    /// был ли файл новой версии под замком, пока «висел запрос прав администратора»
    locked_while_elevated: std::cell::Cell<Option<bool>>,
}

impl Fake {
    /// Временная папка с «установкой для всех», «установкой для себя» и скачанной новой версией.
    fn new(dir: &Path) -> Self {
        for d in ["all", "user", "portable", "update"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let own = dir.join("update").join("Hora-0.9.0.exe");
        std::fs::write(&own, b"new program").unwrap();
        Fake {
            own,
            dir_all: Some(dir.join("all")),
            dir_user: Some(dir.join("user")),
            lock_error: None,
            elevated: Some(0),
            replace_error: None,
            register_error: None,
            launch_error: None,
            steps: Default::default(),
            logs: Default::default(),
            locked_while_elevated: Default::default(),
        }
    }

    fn step(&self, name: &'static str) {
        self.steps.borrow_mut().push(name);
    }

    fn steps(&self) -> Vec<&'static str> {
        self.steps.borrow().clone()
    }

    fn log_text(&self) -> String {
        self.logs.borrow().join("\n")
    }
}

impl Outside for Fake {
    fn dir_all(&self) -> Option<PathBuf> {
        self.dir_all.clone()
    }
    fn dir_user(&self) -> Option<PathBuf> {
        self.dir_user.clone()
    }
    fn lock_for_admin(&self) -> Result<File, String> {
        self.step("lock");
        match self.lock_error {
            Some(e) => Err(e.to_string()),
            None => lock_file(&self.own).map_err(|e| e.to_string()),
        }
    }
    fn elevate(&self) -> Option<u32> {
        self.step("elevate");
        // пока «висит запрос прав», файл новой версии должен быть под замком
        let moved = self.own.with_extension("moved");
        let renamed = std::fs::rename(&self.own, &moved).is_ok();
        if renamed {
            let _ = std::fs::rename(&moved, &self.own);
        }
        self.locked_while_elevated.set(Some(!renamed));
        self.elevated
    }
    fn replace(&self, target: &Path) -> Result<(), String> {
        self.step("replace");
        if let Some(e) = self.replace_error {
            return Err(e.to_string());
        }
        // как настоящий помощник: свой файл — через замок, на место — одним движением
        let (_lock, data) = read_locked(&self.own).map_err(|e| e.to_string())?;
        put_in_place(&data, target, QUICK).map_err(|e| e.to_string())
    }
    fn register(&self, _target: &Path, _dir: &Path) -> Result<(), String> {
        self.step("register");
        self.register_error.map_or(Ok(()), |e| Err(e.to_string()))
    }
    fn launch(&self, _target: &Path) -> Result<(), String> {
        self.step("launch");
        self.launch_error.map_or(Ok(()), |e| Err(e.to_string()))
    }
    fn log(&self, msg: &str) {
        self.logs.borrow_mut().push(msg.to_string());
    }
}

/// Прежняя программа в папке sub («all», «user», «portable»).
fn old_program(dir: &Path, sub: &str) -> PathBuf {
    std::fs::create_dir_all(dir.join(sub)).unwrap();
    let target = dir.join(sub).join("Hora.exe");
    std::fs::write(&target, b"old program").unwrap();
    target
}

#[test]
fn coordinator_replaces_only_hora_exe() {
    let dir = Tmp::new("coord-name");
    let out = Fake::new(&dir);
    for name in ["Other.exe", "Hora.exe.bak", "Hora2.exe", "Hora", "config.ini"] {
        let victim = dir.join("user").join(name);
        std::fs::write(&victim, b"not ours").unwrap();
        assert_eq!(coordinate(&victim, &out), 1, "{name}");
        assert_eq!(std::fs::read(&victim).unwrap(), b"not ours", "{name}: чужой файл не тронут");
    }
    assert_eq!(coordinate(Path::new(""), &out), 1);
    assert_eq!(coordinate(&dir.join("user"), &out), 1, "папка — не программа");
    // ничего не заменяли, прав не просили и ничего не запускали — но причина в журнале есть
    assert!(out.steps().is_empty(), "{:?}", out.steps());
    assert_eq!(out.logs.borrow().len(), 7);
    assert!(out.log_text().contains("Other.exe"), "{}", out.log_text());
    // имя сверяется без учёта регистра
    assert!(is_hora_exe(Path::new(r"C:\Programs\Hora\hora.EXE")) && is_hora_exe(Path::new("Hora.exe")));
    assert!(!is_hora_exe(Path::new(r"C:\Programs\Hora.exe\x")) && !is_hora_exe(Path::new(r"C:\Hora.exe\..")));
}

#[test]
fn coordinator_updates_per_user_install() {
    let dir = Tmp::new("coord-user");
    let out = Fake::new(&dir);
    let target = old_program(&dir, "user");
    assert_eq!(coordinate(&target, &out), 0);
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
    // прав администратора не просили; запись в «Приложениях» обновили; программу запустили
    assert_eq!(out.steps(), ["replace", "register", "launch"]);
    assert!(out.logs.borrow().is_empty(), "{}", out.log_text());
    assert_eq!(names(&dir.join("user")), ["Hora.exe"]);
}

#[test]
fn coordinator_updates_portable_copy_without_registry() {
    let dir = Tmp::new("coord-portable");
    let out = Fake::new(&dir);
    let target = old_program(&dir, "portable");
    assert_eq!(coordinate(&target, &out), 0);
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
    assert_eq!(out.steps(), ["replace", "launch"], "переносная копия в «Приложениях» не значится");
    // папки установки Windows не назвала — обновляем как переносную
    let lost = Fake {
        dir_all: None,
        dir_user: None,
        ..Fake::new(&dir)
    };
    let target = old_program(&dir, "user");
    assert_eq!(coordinate(&target, &lost), 0);
    assert_eq!(lost.steps(), ["replace", "launch"]);
}

#[test]
fn coordinator_keeps_old_version_when_replace_fails() {
    let dir = Tmp::new("coord-fail");
    // заменить не дали: причина в журнале, прежняя программа цела и запущена снова
    let out = Fake {
        replace_error: Some("диск переполнен"),
        ..Fake::new(&dir)
    };
    let target = old_program(&dir, "user");
    assert_eq!(coordinate(&target, &out), 1);
    assert_eq!(std::fs::read(&target).unwrap(), b"old program");
    assert_eq!(out.steps(), ["replace", "launch"], "запись в «Приложениях» не трогаем");
    assert!(out.log_text().contains("диск переполнен"), "{}", out.log_text());
    // настоящая неудача: программа ещё занята — причина тоже доходит до журнала
    let out = Fake::new(&dir);
    let busy = lock_file(&target).unwrap();
    assert_eq!(coordinate(&target, &out), 1);
    drop(busy);
    assert_eq!(std::fs::read(&target).unwrap(), b"old program");
    assert_eq!(names(&dir.join("user")), ["Hora.exe"]);
    assert_eq!(out.logs.borrow().len(), 1, "{}", out.log_text());
    assert_eq!(out.steps(), ["replace", "launch"]);
    // файла новой версии нет (его успели убрать) — тоже отказ с причиной
    let out = Fake::new(&dir);
    std::fs::remove_file(&out.own).unwrap();
    assert_eq!(coordinate(&target, &out), 1);
    assert_eq!(out.logs.borrow().len(), 1);
}

#[test]
fn coordinator_reports_registry_and_launch_trouble() {
    let dir = Tmp::new("coord-after");
    let out = Fake {
        register_error: Some("код 5 (DisplayVersion)"),
        launch_error: Some("файл не найден"),
        ..Fake::new(&dir)
    };
    let target = old_program(&dir, "user");
    // программа заменена — это успех, а мелкие неудачи после него записаны в журнал
    assert_eq!(coordinate(&target, &out), 0);
    assert_eq!(std::fs::read(&target).unwrap(), b"new program");
    assert_eq!(out.steps(), ["replace", "register", "launch"]);
    assert_eq!(out.logs.borrow().len(), 2, "{}", out.log_text());
    assert!(out.log_text().contains("код 5 (DisplayVersion)") && out.log_text().contains("файл не найден"));
}

#[test]
fn coordinator_asks_admin_for_all_users_install() {
    let dir = Tmp::new("coord-all");
    let out = Fake::new(&dir);
    let target = old_program(&dir, "all");
    assert_eq!(coordinate(&target, &out), 0);
    // сам помощник в папку «для всех» не пишет: только замок, запрос прав и запуск программы
    assert_eq!(out.steps(), ["lock", "elevate", "launch"]);
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"old program",
        "заменяет помощник с правами администратора"
    );
    assert_eq!(out.locked_while_elevated.get(), Some(true), "замок держится, пока идёт запрос прав");
    assert!(out.logs.borrow().is_empty());
    // после возврата замок отпущен
    assert!(std::fs::OpenOptions::new().append(true).open(&out.own).is_ok());
    // папка названа в другом регистре и с чертой на конце — это та же установка «для всех»
    let out = Fake {
        dir_all: Some(PathBuf::from(format!("{}\\", dir.join("ALL").display()))),
        ..Fake::new(&dir)
    };
    assert_eq!(coordinate(&target, &out), 0);
    assert_eq!(out.steps(), ["lock", "elevate", "launch"]);
}

#[test]
fn coordinator_explains_every_all_users_failure() {
    let dir = Tmp::new("coord-all-fail");
    let target = old_program(&dir, "all");
    // файл обновления не прошёл проверку — прав даже не просим
    let out = Fake {
        lock_error: Some("подпись обновления не сходится"),
        ..Fake::new(&dir)
    };
    assert_eq!(coordinate(&target, &out), 1);
    assert_eq!(out.steps(), ["lock", "launch"]);
    assert!(out.log_text().contains("подпись обновления не сходится"), "{}", out.log_text());
    // права не подтвердили
    let out = Fake {
        elevated: None,
        ..Fake::new(&dir)
    };
    assert_eq!(coordinate(&target, &out), 1);
    assert_eq!(out.steps(), ["lock", "elevate", "launch"]);
    assert_eq!(out.logs.borrow().len(), 1, "{}", out.log_text());
    // помощник с правами администратора вернул код неудачи: в журнале и число, и объяснение
    for code in [
        APPLY_NO_DIR,
        APPLY_NO_TARGET,
        APPLY_NOT_WRITTEN,
        APPLY_NOT_VERIFIED,
        APPLY_DOWNGRADE,
        APPLY_BUSY,
        1,
        0xC000_0005u32 as i32,
    ] {
        let out = Fake {
            elevated: Some(code as u32),
            ..Fake::new(&dir)
        };
        assert_eq!(coordinate(&target, &out), 1, "код {code}");
        assert_eq!(out.steps(), ["lock", "elevate", "launch"], "прежняя программа запущена снова");
        let log = out.log_text();
        assert_eq!(out.logs.borrow().len(), 1, "{log}");
        assert!(log.contains(&format!("код {}", code as u32)), "{log}");
        assert!(log.contains(apply_code_text(code as u32)), "{log}");
    }
    // во всех этих случаях в папку «для всех» никто не писал
    assert_eq!(std::fs::read(&target).unwrap(), b"old program");
    assert_eq!(names(&dir.join("all")), ["Hora.exe"]);
}
