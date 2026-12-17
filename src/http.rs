// HTTP-запросы через встроенный в Windows WinHTTP: без сторонних библиотек,
// с системным прокси и системными сертификатами.
use crate::i18n::{en, tr};
use crate::util::wide;
use std::ffi::c_void;
use std::io::Write;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

/// Картинка меньше этого размера — не обои, а заглушка или страница с ошибкой.
const MIN_IMAGE_BYTES: u64 = 10 * 1024;

struct H(*mut c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: хэндл получен от WinHTTP, не null, и владеет им только эта обёртка
            // (копий нет), поэтому закрывается он ровно один раз.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// Открытый запрос: держим все три хэндла, чтобы закрылись в правильном порядке
/// (поля уничтожаются сверху вниз: запрос, соединение, сессия).
struct Request {
    req: H,
    _conn: H,
    _sess: H,
}

/// Куда идём: части адреса вида `https://host[:port]/path`.
#[derive(Debug, PartialEq)]
struct Target<'a> {
    host: &'a str,
    port: u16,
    /// Путь вместе с «?запросом»; пустым не бывает — минимум «/».
    path: &'a str,
}

/// Сообщение на языке интерфейса (тексты с подстановкой переводим на месте, как во всей программе).
fn msg(ru: String, eng: String) -> String {
    if en() {
        eng
    } else {
        ru
    }
}

/// Вид сбоя запроса. По нему вызывающий решает, что делать дальше (повторять, ждать, идти запасным
/// путём), не заглядывая в текст: текст переводится на язык интерфейса и может поменяться.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FailKind {
    /// Сервер ответил «слишком много запросов» (HTTP 429) — его надо оставить в покое.
    TooMany,
    /// Сервер ответил другим кодом, не 200.
    Status(u32),
    /// Сервер недоступен: нет связи, нет ответа, обрыв или слишком долгая загрузка.
    Network,
    /// Остальное: неправильный адрес, ошибка диска, негодный файл.
    Other,
}

/// Сбой запроса: вид (для кода) и готовый текст (для пользователя и журнала).
#[derive(Debug, Clone, PartialEq)]
pub struct Fail {
    pub kind: FailKind,
    pub text: String,
}

impl Fail {
    fn network(text: String) -> Self {
        Fail {
            kind: FailKind::Network,
            text,
        }
    }

    fn other(text: String) -> Self {
        Fail {
            kind: FailKind::Other,
            text,
        }
    }
}

/// Ответ сервера с кодом не 200 — какой это сбой.
fn status_fail(host: &str, status: u32) -> Fail {
    let kind = if status == 429 {
        FailKind::TooMany
    } else {
        FailKind::Status(status)
    };
    let text = msg(format!("{host} ответил HTTP {status}"), format!("{host} replied HTTP {status}"));
    Fail { kind, text }
}

/// Код последней ошибки Windows. Читать сразу после неудачного вызова, пока его не затёрли.
fn last_error() -> u32 {
    // SAFETY: функция только читает число, которое Windows хранит для текущего потока.
    unsafe { GetLastError() }
}

/// Разбирает адрес на сервер, порт и путь. Сеть не трогает.
fn parse_url(url: &str) -> Result<Target<'_>, String> {
    let bad = || msg(format!("непонятный адрес: {url}"), format!("invalid address: {url}"));
    // только защищённое соединение: подменить ответ по дороге нельзя
    let rest = url.strip_prefix("https://").ok_or_else(bad)?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        // адрес IPv6 пишется в скобках и сам состоит из двоеточий: «[::1]» — это ещё не порт
        Some((_, p)) if p.ends_with(']') => (hostport, 443),
        // мусор вместо порта — ошибка: молча уйти на 443 значило бы стучаться не туда, куда просили
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => match p.parse::<u16>() {
            Ok(port) if port != 0 => (h, port),
            _ => return Err(bad()),
        },
        Some(_) => return Err(bad()),
        None => (hostport, 443),
    };
    // «?», «#», «@» и пробелы в имени сервера значат, что адрес собран неправильно
    // (нет «/» перед запросом, логин в адресе) — такой запрос ушёл бы не туда
    if host.is_empty() || host.chars().any(|c| c.is_whitespace() || c.is_control() || "?#@\\".contains(c)) {
        return Err(bad());
    }
    Ok(Target { host, port, path })
}

fn open(url: &str) -> Result<Request, Fail> {
    let Target { host, port, path } = parse_url(url).map_err(Fail::other)?;
    // строки для WinHTTP держим в переменных: указатели на них должны жить до конца вызовов
    let agent = wide(concat!("Hora/", env!("CARGO_PKG_VERSION"), " (+Windows)"));
    let host_w = wide(host);
    let verb = wide("GET");
    let path_w = wide(path);
    // SAFETY: все строковые указатели смотрят на живые буферы UTF-16 с нулём в конце (переменные
    // выше), остальные указатели — null там, где WinHTTP это разрешает. Каждый хэндл сразу
    // кладётся в H (закроется при любом выходе из функции) и проверяется на null до использования.
    // status и len — локальные переменные, WinHTTP пишет в них только во время вызова и не больше
    // len байт. Все вызовы синхронные и идут в одном потоке.
    unsafe {
        let sess = H(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        ));
        if sess.0.is_null() {
            let code = last_error();
            return Err(Fail::other(msg(
                format!("не удалось запустить WinHTTP (код {code})"),
                format!("could not start WinHTTP (code {code})"),
            )));
        }
        // если не выставились — останутся сроки ожидания по умолчанию, это не повод отменять запрос
        WinHttpSetTimeouts(sess.0, 10_000, 10_000, 20_000, 30_000);
        let conn = H(WinHttpConnect(sess.0, host_w.as_ptr(), port, 0));
        if conn.0.is_null() {
            return Err(Fail::network(msg(
                format!("не удалось подключиться к {host}"),
                format!("could not connect to {host}"),
            )));
        }
        let req = H(WinHttpOpenRequest(
            conn.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            let code = last_error();
            return Err(Fail::other(msg(
                format!("не удалось подготовить запрос к {host} (код {code})"),
                format!("could not prepare a request to {host} (code {code})"),
            )));
        }
        // Вход на корпоративный прокси работает и с уровнем по умолчанию (MEDIUM);
        // уровень LOW не ставим: он отдавал бы учётные данные Windows любому серверу.
        if WinHttpSendRequest(req.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(req.0, std::ptr::null_mut()) == 0
        {
            let code = last_error();
            return Err(Fail::network(msg(
                format!("нет ответа от {host} (код {code})"),
                format!("no response from {host} (code {code})"),
            )));
        }
        let mut status: u32 = 0;
        let mut len: u32 = 4;
        let got_status = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut c_void,
            &mut len,
            std::ptr::null_mut(),
        );
        // без этой проверки сбой чтения выглядел бы как «сервер ответил HTTP 0»
        if got_status == 0 {
            let code = last_error();
            return Err(Fail::network(msg(
                format!("не удалось прочитать код ответа от {host} (код {code})"),
                format!("could not read the response status from {host} (code {code})"),
            )));
        }
        if status != 200 {
            return Err(status_fail(host, status));
        }
        Ok(Request {
            req,
            _conn: conn,
            _sess: sess,
        })
    }
}

/// Дольше этого одну загрузку не ждём: сервер, отдающий по байту раз в полминуты,
/// не должен держать её вечно.
const BODY_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(180);

/// Перекачивает тело ответа кусками из `read` в `sink` и следит за тремя вещами: обрывом, общим
/// временем и размером. Сети не касается — поэтому всё это проверяется тестами без сервера.
/// `read` заполняет буфер и возвращает число байт (0 — тело кончилось, None — связь оборвалась);
/// `late` отвечает, вышло ли время. Возвращает, сколько байт передано в `sink`.
fn pump(
    mut read: impl FnMut(&mut [u8]) -> Option<usize>,
    mut late: impl FnMut() -> bool,
    limit: usize,
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<usize, Fail> {
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        if late() {
            return Err(Fail::network(tr("скачивание идёт слишком долго").into()));
        }
        let Some(got) = read(&mut buf) else {
            return Err(Fail::network(tr("обрыв при скачивании").into()));
        };
        if got == 0 {
            return Ok(total);
        }
        // больше, чем просили прочитать, настоящий читатель не вернёт; на всякий случай не верим на слово
        let got = got.min(buf.len());
        total += got;
        if total > limit {
            return Err(Fail::other(tr("файл слишком большой").into()));
        }
        sink(&buf[..got]).map_err(Fail::other)?;
    }
}

/// Читает тело ответа кусками и отдаёт каждый кусок в `sink`.
fn read_body(r: &Request, limit: usize, sink: impl FnMut(&[u8]) -> Result<(), String>) -> Result<usize, Fail> {
    let start = std::time::Instant::now();
    pump(
        |buf| {
            let mut got: u32 = 0;
            // SAFETY: хэндл запроса открыт, пока жив `r`; buf — наш буфер, его настоящая длина
            // (64 КБ, в u32 помещается) передана рядом, так что WinHTTP не выйдет за его край;
            // got — локальная переменная, в неё пишут только во время вызова.
            let ok = unsafe { WinHttpReadData(r.req.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) };
            (ok != 0).then_some(got as usize)
        },
        || start.elapsed() > BODY_TIME_LIMIT,
        limit,
        sink,
    )
}

/// Небольшой ответ целиком в память (например, JSON от API). Ошибка — с видом сбоя.
pub fn get_text_ex(url: &str) -> Result<String, Fail> {
    let r = open(url)?;
    let mut out = Vec::new();
    read_body(&r, 4 * 1024 * 1024, |c| {
        out.extend_from_slice(c);
        Ok(())
    })?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// Небольшой ответ целиком в память; ошибка — готовым текстом.
pub fn get_text(url: &str) -> Result<String, String> {
    get_text_ex(url).map_err(|e| e.text)
}

// ---------------- проверка скачанного файла ----------------

/// Чем скачанный файл не подошёл.
#[derive(Debug, PartialEq)]
enum Bad {
    /// Пустой или слишком маленький, чтобы быть тем, что просили.
    Empty,
    /// По первым байтам — не JPEG и не PNG.
    NotImage,
}

impl Bad {
    fn text(&self) -> String {
        match self {
            Bad::Empty => tr("скачался пустой файл").into(),
            Bad::NotImage => tr("скачался не JPEG/PNG — пропускаю").into(),
        }
    }
}

/// JPEG начинается с FF D8 FF, PNG — с 89 50 4E 47.
fn is_image_head(head: &[u8]) -> bool {
    head.starts_with(&[0xFF, 0xD8, 0xFF]) || head.starts_with(&[0x89, b'P', b'N', b'G'])
}

/// Это действительно картинка? Смотрим на первые байты файла, а не на расширение:
/// вместо картинки сервер может прислать страницу с ошибкой.
fn is_image_file(path: &Path) -> bool {
    let mut head = [0u8; 4];
    std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .is_ok()
        && is_image_head(&head)
}

/// Размер файла на диске; файл, который не удалось прочитать, считаем пустым.
fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Любой файл: годится, если в нём есть хоть что-то.
fn check_file(path: &Path) -> Result<(), Bad> {
    if file_len(path) == 0 {
        return Err(Bad::Empty);
    }
    Ok(())
}

/// Картинка для обоев: больше 10 КБ и действительно JPEG или PNG.
fn check_image(path: &Path) -> Result<(), Bad> {
    if file_len(path) <= MIN_IMAGE_BYTES {
        return Err(Bad::Empty);
    }
    if !is_image_file(path) {
        return Err(Bad::NotImage);
    }
    Ok(())
}

/// Конец загрузки: проверить временный файл и дать ему настоящее имя. Если что-то не так
/// (обрыв, файл не прошёл проверку, не переименовался) — временный файл удаляется.
fn finish(tmp: &Path, dst: &Path, got: Result<usize, Fail>, check: impl FnOnce(&Path) -> Result<(), Bad>) -> Result<(), Fail> {
    let res = got
        .and_then(|_| check(tmp).map_err(|bad| Fail::other(bad.text())))
        .and_then(|()| std::fs::rename(tmp, dst).map_err(|e| Fail::other(e.to_string())));
    if res.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    res
}

/// Имя временного файла загрузки: полное имя назначения + «.part». Расширение не заменяем:
/// иначе у `a.jpg` и `a.png` (или у `Hora.exe` и `Hora.sig`) временный файл был бы один на двоих,
/// и две загрузки портили бы друг друга.
fn part_path(dst: &Path) -> PathBuf {
    let mut name = dst.as_os_str().to_os_string();
    name.push(".part");
    PathBuf::from(name)
}

/// Общая часть загрузок на диск: пишем во временный файл рядом (не держа всё в памяти)
/// и переименовываем только после проверки — недокачанный или негодный файл никогда
/// не появится под настоящим именем.
fn fetch_to(url: &str, dst: &Path, limit: usize, check: impl FnOnce(&Path) -> Result<(), Bad>) -> Result<(), Fail> {
    let r = open(url)?;
    let tmp = part_path(dst);
    let mut f = std::fs::File::create(&tmp).map_err(|e| Fail::other(e.to_string()))?;
    let got = read_body(&r, limit, |c| f.write_all(c).map_err(|e| e.to_string()));
    // закрыть до проверки и переименования: открытый файл Windows переименовать не даст
    drop(f);
    finish(&tmp, dst, got, check)
}

/// Скачать на диск любой файл (не картинку) не больше `limit` байт.
pub fn download_file(url: &str, dst: &Path, limit: usize) -> Result<(), String> {
    fetch_to(url, dst, limit, check_file).map_err(|e| e.text)
}

/// Скачать на диск картинку для обоев (JPEG или PNG, до 80 МБ). Ошибка — с видом сбоя.
pub fn download_ex(url: &str, dst: &Path) -> Result<(), Fail> {
    fetch_to(url, dst, 80 * 1024 * 1024, check_image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Своя временная папка на каждый тест (с номером процесса — параллельные запуски не мешают).
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("hora-http-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Файл нужного размера с заданным началом.
    fn body(head: &[u8], len: usize) -> Vec<u8> {
        let mut v = head.to_vec();
        v.resize(len, 0x55);
        v
    }

    const JPEG: [u8; 4] = [0xFF, 0xD8, 0xFF, 0xE0];
    const PNG: [u8; 4] = [0x89, b'P', b'N', b'G'];

    fn target<'a>(host: &'a str, port: u16, path: &'a str) -> Result<Target<'a>, String> {
        Ok(Target { host, port, path })
    }

    #[test]
    fn url_only_https() {
        for url in [
            "http://example.com/a",
            "ftp://example.com/a",
            "example.com/a",
            "//example.com/a",
            "HTTPS://example.com/",
            "",
        ] {
            let err = parse_url(url).unwrap_err();
            assert!(err.contains(url), "в ошибке должен быть сам адрес: {err}");
        }
    }

    #[test]
    fn url_without_path() {
        assert_eq!(parse_url("https://example.com"), target("example.com", 443, "/"));
        assert_eq!(parse_url("https://example.com/"), target("example.com", 443, "/"));
        assert_eq!(parse_url("https://example.com:8443"), target("example.com", 8443, "/"));
    }

    #[test]
    fn url_with_path_and_query() {
        let url = "https://api.example.com/v1/search?name=a%20b&count=6";
        assert_eq!(parse_url(url), target("api.example.com", 443, "/v1/search?name=a%20b&count=6"));
        // двоеточие и «@» в пути — это не порт и не логин
        assert_eq!(
            parse_url("https://example.com/a:80/b@c?t=12:30"),
            target("example.com", 443, "/a:80/b@c?t=12:30")
        );
    }

    #[test]
    fn url_with_port() {
        assert_eq!(parse_url("https://example.com:8443/a/b"), target("example.com", 8443, "/a/b"));
        assert_eq!(parse_url("https://example.com:443/"), target("example.com", 443, "/"));
        assert_eq!(parse_url("https://example.com:65535/"), target("example.com", 65535, "/"));
        assert_eq!(parse_url("https://192.168.1.10:8080/x"), target("192.168.1.10", 8080, "/x"));
    }

    #[test]
    fn url_garbage_port_is_error() {
        for url in [
            "https://example.com:abc/",
            "https://example.com:/",
            "https://example.com:",
            "https://example.com:0/",
            "https://example.com:65536/",
            "https://example.com:99999999999/",
            "https://example.com:-1/",
            "https://example.com:+443/",
            "https://example.com:44 3/",
            "https://example.com:443x/",
        ] {
            assert!(parse_url(url).is_err(), "{url} должен быть ошибкой, а не портом 443");
        }
    }

    #[test]
    fn url_bad_host_is_error() {
        for url in [
            "https://",
            "https:///path",
            "https://:443/",
            "https://user@example.com/",
            "https://example.com?x=1",
            "https://exa mple.com/",
        ] {
            assert!(parse_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn url_ipv6_in_brackets() {
        assert_eq!(parse_url("https://[::1]/x"), target("[::1]", 443, "/x"));
        assert_eq!(parse_url("https://[2001:db8::1]:8443/x"), target("[2001:db8::1]", 8443, "/x"));
    }

    #[test]
    fn image_head() {
        assert!(is_image_head(&JPEG));
        assert!(is_image_head(&[0xFF, 0xD8, 0xFF])); // у JPEG хватает трёх байт
        assert!(is_image_head(&PNG));
        assert!(is_image_head(&body(&PNG, 100)));
        assert!(!is_image_head(b"<!DOCTYPE html>"));
        assert!(!is_image_head(b"GIF89a"));
        assert!(!is_image_head(b"RIFF....WEBP"));
        assert!(!is_image_head(&[0xFF, 0xD8]));
        assert!(!is_image_head(&[0x89, b'P', b'N']));
        assert!(!is_image_head(&[]));
    }

    #[test]
    fn image_file_is_judged_by_first_bytes() {
        let t = TempDir::new("image-file");
        // расширение ничего не значит — только начало файла
        assert!(is_image_file(&t.file("a.txt", &body(&JPEG, 64))));
        assert!(is_image_file(&t.file("b.txt", &body(&PNG, 64))));
        assert!(!is_image_file(&t.file("c.jpg", b"<html><body>404</body></html>")));
        assert!(!is_image_file(&t.file("short.jpg", &[0xFF, 0xD8, 0xFF]))); // короче четырёх байт
        assert!(!is_image_file(&t.file("empty.jpg", b"")));
        assert!(!is_image_file(&t.0.join("missing.jpg")));
    }

    #[test]
    fn any_file_must_not_be_empty() {
        let t = TempDir::new("check-file");
        assert_eq!(check_file(&t.file("sig", b"x")), Ok(()));
        assert_eq!(check_file(&t.file("page", b"<html>")), Ok(())); // содержимое здесь не проверяется
        assert_eq!(check_file(&t.file("empty", b"")), Err(Bad::Empty));
        assert_eq!(check_file(&t.0.join("missing")), Err(Bad::Empty));
    }

    #[test]
    fn image_must_be_big_enough_and_real() {
        let t = TempDir::new("check-image");
        assert_eq!(check_image(&t.file("ok.jpg", &body(&JPEG, 10 * 1024 + 1))), Ok(()));
        assert_eq!(check_image(&t.file("ok.png", &body(&PNG, 50_000))), Ok(()));
        // ровно 10 КБ — ещё мало (граница не входит)
        assert_eq!(check_image(&t.file("edge.jpg", &body(&JPEG, 10 * 1024))), Err(Bad::Empty));
        assert_eq!(check_image(&t.file("tiny.png", &body(&PNG, 500))), Err(Bad::Empty));
        assert_eq!(check_image(&t.file("empty.jpg", b"")), Err(Bad::Empty));
        assert_eq!(check_image(&t.0.join("missing.jpg")), Err(Bad::Empty));
        // большая страница с ошибкой вместо картинки
        assert_eq!(check_image(&t.file("page.jpg", &body(b"<html>", 20_000))), Err(Bad::NotImage));
    }

    #[test]
    fn finish_renames_good_file() {
        let t = TempDir::new("finish-ok");
        let dst = t.0.join("pic.jpg");
        let tmp = t.file("pic.jpg.part", &body(&JPEG, 20_000));
        assert_eq!(finish(&tmp, &dst, Ok(20_000), check_image), Ok(()));
        assert!(!tmp.exists());
        assert_eq!(std::fs::read(&dst).unwrap(), body(&JPEG, 20_000));
    }

    #[test]
    fn finish_replaces_old_file() {
        let t = TempDir::new("finish-replace");
        let dst = t.file("Hora.sig", b"old");
        let tmp = t.file("Hora.sig.part", b"new");
        assert_eq!(finish(&tmp, &dst, Ok(3), check_file), Ok(()));
        assert_eq!(std::fs::read(&dst).unwrap(), b"new");
        assert!(!tmp.exists());
    }

    #[test]
    fn finish_removes_rejected_file() {
        let t = TempDir::new("finish-bad");
        let dst = t.file("pic.jpg", b"old picture");
        let tmp = t.file("pic.jpg.part", &body(b"<html>", 20_000));
        let err = finish(&tmp, &dst, Ok(20_000), check_image).unwrap_err();
        assert_eq!(err.text, Bad::NotImage.text());
        // негодный файл — не повод считать сервер недоступным
        assert_eq!(err.kind, FailKind::Other);
        assert!(!tmp.exists(), "негодный временный файл должен быть удалён");
        assert_eq!(std::fs::read(&dst).unwrap(), b"old picture", "прежний файл не тронут");

        let tmp = t.file("empty.sig.part", b"");
        assert!(finish(&tmp, &t.0.join("empty.sig"), Ok(0), check_file).is_err());
        assert!(!tmp.exists());
        assert!(!t.0.join("empty.sig").exists());
    }

    #[test]
    fn finish_keeps_download_error_and_cleans_up() {
        let t = TempDir::new("finish-err");
        let dst = t.0.join("pic.jpg");
        // оборвалось на середине: на диске лежит начало настоящей картинки
        let tmp = t.file("pic.jpg.part", &body(&JPEG, 20_000));
        let res = finish(&tmp, &dst, Err(Fail::network("обрыв".into())), |_| {
            panic!("после ошибки загрузки файл не проверяют")
        });
        // и текст, и вид ошибки доходят до вызывающего без изменений
        assert_eq!(res, Err(Fail::network("обрыв".into())));
        assert!(!tmp.exists());
        assert!(!dst.exists());
    }

    #[test]
    fn finish_cleans_up_when_rename_fails() {
        let t = TempDir::new("finish-rename");
        let tmp = t.file("a.bin.part", b"data");
        // папки назначения нет — переименовать некуда
        let dst = t.0.join("no-such-dir").join("a.bin");
        assert!(finish(&tmp, &dst, Ok(4), check_file).is_err());
        assert!(!tmp.exists());
    }

    // ---- временное имя загрузки ----

    // Раньше расширение заменялось на «part»: у a.jpg и a.png временный файл был общий.
    #[test]
    fn part_name_is_unique_per_file() {
        let jpg = part_path(Path::new("C:\\cache\\a.jpg"));
        let png = part_path(Path::new("C:\\cache\\a.png"));
        assert_ne!(jpg, png, "у разных файлов должны быть разные временные имена");
        assert_eq!(jpg, PathBuf::from("C:\\cache\\a.jpg.part"));
        assert_eq!(png, PathBuf::from("C:\\cache\\a.png.part"));
        // обновление качает Hora.exe и Hora.sig в одну папку — и им нельзя делить временный файл
        assert_ne!(part_path(Path::new("Hora.exe")), part_path(Path::new("Hora.sig")));
    }

    #[test]
    fn part_name_stays_next_to_the_file_and_is_cleaned_as_part() {
        let dst = Path::new("C:\\cache\\wallhaven-ab12cd.jpg");
        let part = part_path(dst);
        assert_eq!(
            part.parent(),
            dst.parent(),
            "временный файл — в той же папке (переименование без копирования)"
        );
        // уборка кэша узнаёт недокачанные файлы по расширению «part»
        assert_eq!(part.extension().and_then(|e| e.to_str()), Some("part"));
        // имя без расширения и имя с точками — тоже без сюрпризов
        assert_eq!(part_path(Path::new("file")), PathBuf::from("file.part"));
        assert_eq!(part_path(Path::new("a.tar.gz")), PathBuf::from("a.tar.gz.part"));
    }

    // ---- вид ошибки по коду ответа ----

    #[test]
    fn status_429_means_too_many_requests() {
        let f = status_fail("wallhaven.cc", 429);
        assert_eq!(f.kind, FailKind::TooMany);
        assert!(f.text.contains("wallhaven.cc") && f.text.contains("429"), "{}", f.text);
        for code in [301, 403, 404, 500, 503] {
            let f = status_fail("example.com", code);
            assert_eq!(f.kind, FailKind::Status(code));
            assert!(f.text.contains(&code.to_string()));
        }
    }

    #[test]
    fn bad_address_is_not_a_network_failure() {
        // до сети дело не доходит: адрес отвергнут разбором
        let err = open("http://example.com/").err().expect("http без s не открываем");
        assert_eq!(err.kind, FailKind::Other);
        assert_eq!(get_text("ftp://example.com/x"), Err(err_text("ftp://example.com/x")));
        assert_eq!(
            download_ex("example.com/a.jpg", Path::new("a.jpg")).unwrap_err().kind,
            FailKind::Other
        );
    }

    fn err_text(url: &str) -> String {
        parse_url(url).unwrap_err()
    }

    // ---- перекачка тела ответа: обрыв, лимит размера, срок ----

    /// «Сервер» для pump: отдаёт заранее заданные куски; None в списке — обрыв связи.
    fn feed(chunks: Vec<Option<Vec<u8>>>) -> impl FnMut(&mut [u8]) -> Option<usize> {
        let mut it = chunks.into_iter();
        move |buf: &mut [u8]| match it.next() {
            Some(Some(c)) => {
                buf[..c.len()].copy_from_slice(&c);
                Some(c.len())
            }
            Some(None) => None,
            None => Some(0), // куски кончились — тело ответа кончилось
        }
    }

    #[test]
    fn pump_delivers_whole_body_in_order() {
        let mut out = Vec::new();
        let total = pump(
            feed(vec![Some(b"abc".to_vec()), Some(b"de".to_vec()), Some(b"f".to_vec())]),
            || false,
            100,
            |c| {
                out.extend_from_slice(c);
                Ok(())
            },
        );
        assert_eq!(total, Ok(6));
        assert_eq!(out, b"abcdef");
        // пустой ответ — не ошибка чтения (годится ли он, решает проверка файла)
        assert_eq!(pump(feed(vec![]), || false, 100, |_| Ok(())), Ok(0));
    }

    #[test]
    fn pump_reports_broken_connection() {
        let mut out = Vec::new();
        let err = pump(
            feed(vec![Some(b"abc".to_vec()), None, Some(b"never".to_vec())]),
            || false,
            100,
            |c| {
                out.extend_from_slice(c);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err.kind, FailKind::Network);
        assert_eq!(err.text, tr("обрыв при скачивании"));
        assert_eq!(out, b"abc", "после обрыва читать дальше нельзя");
    }

    #[test]
    fn pump_stops_at_size_limit() {
        let mut out = Vec::new();
        let mut reads = 0;
        let mut server = feed(vec![Some(vec![1; 40]), Some(vec![2; 40]), Some(vec![3; 40]), Some(vec![4; 40])]);
        let err = pump(
            |buf| {
                reads += 1;
                server(buf)
            },
            || false,
            100,
            |c| {
                out.extend_from_slice(c);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err.text, tr("файл слишком большой"));
        assert_eq!(err.kind, FailKind::Other);
        // кусок, с которым размер перешёл предел, на диск уже не пишется, и дальше сервер не читаем
        assert_eq!(out.len(), 80);
        assert_eq!(reads, 3);
        // ровно предел — ещё можно
        assert_eq!(
            pump(feed(vec![Some(vec![0; 60]), Some(vec![0; 40])]), || false, 100, |_| Ok(())),
            Ok(100)
        );
    }

    #[test]
    fn pump_gives_up_when_time_is_out() {
        // сервер отдаёт по байту без конца — останавливает только срок
        let mut asked = 0;
        let mut got = 0usize;
        let err = pump(
            |buf| {
                buf[0] = b'x';
                Some(1)
            },
            || {
                asked += 1;
                asked > 5
            },
            usize::MAX,
            |c| {
                got += c.len();
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(err.kind, FailKind::Network);
        assert_eq!(err.text, tr("скачивание идёт слишком долго"));
        assert_eq!(got, 5);
        // срок вышел ещё до первого чтения — сервер не трогаем вовсе
        let mut touched = false;
        let res = pump(
            |_| {
                touched = true;
                Some(0)
            },
            || true,
            100,
            |_| Ok(()),
        );
        assert!(res.is_err() && !touched);
    }

    #[test]
    fn pump_stops_when_disk_write_fails() {
        let mut reads = 0;
        let mut server = feed(vec![Some(b"abc".to_vec()), Some(b"def".to_vec())]);
        let err = pump(
            |buf| {
                reads += 1;
                server(buf)
            },
            || false,
            100,
            |_| Err("диск полон".to_string()),
        )
        .unwrap_err();
        assert_eq!(
            err,
            Fail {
                kind: FailKind::Other,
                text: "диск полон".into()
            }
        );
        assert_eq!(reads, 1, "после ошибки записи качать дальше незачем");
    }

    #[test]
    fn pump_does_not_trust_reader_beyond_buffer() {
        // читатель «вернул» больше, чем помещается в буфер, — за край буфера не выходим
        let mut n = 0;
        let mut seen = 0usize;
        let res = pump(
            |buf| {
                n += 1;
                if n == 1 {
                    Some(buf.len() + 1000)
                } else {
                    Some(0)
                }
            },
            || false,
            usize::MAX,
            |c| {
                seen = c.len();
                Ok(())
            },
        );
        assert_eq!(res, Ok(64 * 1024));
        assert_eq!(seen, 64 * 1024);
    }
}
