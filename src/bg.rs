// Подготовка фона для окна часов.
// В Windows 11 24H2 рабочий стол собирается так, что прозрачное окно внутри него не видно.
// Поэтому окно часов непрозрачное и закрывает весь монитор: оно само рисует обои + часы.
// Чтобы не держать картинку в памяти, обои один раз масштабируются под каждый монитор (как это делает Windows)
// и сохраняются в файлы cache\bg-N.raw; при перерисовке читается только полоска под часами.
//
// Формат файла фона: 4 байта подписи «WCBG», ширина и высота (по 4 байта, младший байт первым),
// дальше точки строками сверху вниз, по 4 байта на точку: синий, зелёный, красный, запасной.
use crate::gdip::{self, G};
use crate::util::{log, wide};
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;

const MAGIC: &[u8; 4] = b"WCBG";
const HEADER: u64 = 12;

fn reg_str(key: &str, name: &str) -> Option<String> {
    // SAFETY: RegGetValueW пишет в buf не больше `size` байт — это ровно размер буфера (1024 символа
    // по 2 байта); строки с именами — UTF-16 с нулём на конце и живут до конца вызова.
    unsafe {
        let mut buf = vec![0u16; 1024];
        let mut size = (buf.len() * 2) as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        );
        if r != 0 {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

/// Что сейчас стоит на рабочем столе: файл, способ растяжения, цвет фона.
pub struct Source {
    pub path: Option<PathBuf>,
    pub style: u32, // 0 центр, 1 плитка, 2 растянуть, 6 вписать, 10 заполнить, 22 на все экраны
    pub color: u32, // 0x00BBGGRR
}

/// Способ раскладки обоев по записям реестра: `style` — значение WallpaperStyle (нет или не число —
/// «заполнить», 10). «Плитка» хранится отдельно: это стиль 0 плюс TileWallpaper = 1, поэтому `tile`
/// спрашиваем, только когда стиль 0.
fn wallpaper_style(style: Option<&str>, tile: impl FnOnce() -> Option<String>) -> u32 {
    let style: u32 = style.and_then(|s| s.trim().parse().ok()).unwrap_or(10);
    if style == 0 && tile().map(|s| s.trim() == "1").unwrap_or(false) {
        1
    } else {
        style
    }
}

/// Цвет фона рабочего стола из строки реестра вида «R G B» → 0x00BBGGRR.
/// Всё, что не похоже на три числа от 0 до 255, — чёрный.
fn parse_color(s: &str) -> u32 {
    let v: Vec<u32> = s.split_whitespace().filter_map(|x| x.parse::<u8>().ok()).map(u32::from).collect();
    if v.len() == 3 {
        v[0] | (v[1] << 8) | (v[2] << 16)
    } else {
        0
    }
}

pub fn current_source() -> Source {
    let mut path = reg_str("Control Panel\\Desktop", "WallPaper")
        .map(PathBuf::from)
        .filter(|p| p.is_file());
    if path.is_none() {
        // Windows хранит копию текущих обоев здесь
        if let Ok(appdata) = std::env::var("APPDATA") {
            let t = PathBuf::from(appdata).join("Microsoft\\Windows\\Themes\\TranscodedWallpaper");
            if t.is_file() {
                path = Some(t);
            }
        }
    }
    let desktop = "Control Panel\\Desktop";
    let style = wallpaper_style(reg_str(desktop, "WallpaperStyle").as_deref(), || reg_str(desktop, "TileWallpaper"));
    let color = reg_str("Control Panel\\Colors", "Background").map(|s| parse_color(&s)).unwrap_or(0);
    Source { path, style, color }
}

/// Файл фона для монитора с номером `i` (номер — в списке clock::monitors()).
pub fn file_for(cache: &Path, i: usize) -> PathBuf {
    cache.join(format!("bg-{i}.raw"))
}

/// Прошлый фон монитора — нужен для анимации перехода со старых обоев на новые.
pub fn prev_for(cache: &Path, i: usize) -> PathBuf {
    cache.join(format!("bg-{i}.prev.raw"))
}

/// Файл с ключом фона монитора (см. key_of).
fn key_file(cache: &Path, i: usize) -> PathBuf {
    cache.join(format!("bg-{i}.key"))
}

/// Ключ, по которому понятно, что фон уже собран под эти обои и этот монитор.
fn key_of(path: &Option<PathBuf>, src: &Source, r: &RECT) -> String {
    let (p, m) = match path {
        Some(p) => {
            let m = std::fs::metadata(p)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            (p.display().to_string(), m)
        }
        None => (String::new(), 0),
    };
    format!("{p}|{m}|{}|{}|{},{},{},{}", src.style, src.color, r.left, r.top, r.right, r.bottom)
}

/// Какие обои стоят на каждом из мониторов (по словам Windows; если не ответила — общие из реестра).
fn wallpapers_for(mons: &[RECT], src: &Source) -> Vec<Option<PathBuf>> {
    // «на все экраны»: картинка одна; Windows при этом отдаёт по мониторам устаревшие пути — берём общий
    if src.style == 22 {
        return mons.iter().map(|_| src.path.clone()).collect();
    }
    let dw = crate::wallpaper::DesktopWallpaper::new();
    let list = dw.as_ref().map(|d| d.monitors()).unwrap_or_default();
    mons.iter()
        .map(|r| {
            let own = list
                .iter()
                .find(|m| crate::util::same_rect(&m.rect, r))
                .and_then(|m| dw.as_ref().and_then(|d| d.wallpaper_of(&m.id)));
            own.filter(|p| p.is_file()).or_else(|| src.path.clone())
        })
        .collect()
}

fn key_matches(cache: &Path, i: usize, key: &str) -> bool {
    std::fs::read_to_string(key_file(cache, i)).map(|k| k == key).unwrap_or(false) && valid_file(&file_for(cache, i))
}

/// Открывает файл фона и читает заголовок: (файл, ширина, высота). None — файла нет, подпись не та,
/// размеры неправдоподобны или файл короче, чем обещает заголовок (битый — пересоберём).
fn open_raw(file: &Path) -> Option<(std::fs::File, i32, i32)> {
    let mut f = std::fs::File::open(file).ok()?;
    let mut head = [0u8; HEADER as usize];
    f.read_exact(&mut head).ok()?;
    if &head[..4] != MAGIC {
        return None;
    }
    let bw = i32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let bh = i32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    sane_size(&f, bw, bh).then_some((f, bw, bh))
}

/// Файл фона цел: верная подпись и размер совпадает с заголовком (битый — пересоберём).
fn valid_file(file: &Path) -> bool {
    open_raw(file).is_some()
}

/// Фон уже собран для всех мониторов?
pub fn is_fresh(cache: &Path, mons: &[RECT]) -> bool {
    let _com = crate::wallpaper::ComGuard::new();
    let src = current_source();
    let paths = wallpapers_for(mons, &src);
    mons.iter()
        .enumerate()
        .all(|(i, r)| key_matches(cache, i, &key_of(&paths[i], &src, r)))
}

/// Куда на холсте w×h ложится картинка iw×ih при способе раскладки `style` (как это делает Windows):
/// список прямоугольников (x, y, ширина, высота) — их несколько только у «плитки».
/// `span` — для режима «на все экраны»: (ширина и высота всего рабочего стола, сдвиг монитора от его угла).
fn place_rects(style: u32, (w, h): (i32, i32), (iw, ih): (u32, u32), span: (i32, i32, i32, i32)) -> Vec<(i32, i32, i32, i32)> {
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    if iw == 0 || ih == 0 {
        return rects; // пустую картинку класть некуда (и «плитка» шагала бы по нулю бесконечно)
    }
    let (fw, fh) = (iw as f32, ih as f32);
    let (sw, sh) = (w as f32, h as f32);
    match style {
        2 => rects.push((0, 0, w, h)), // растянуть
        6 => {
            let s = (sw / fw).min(sh / fh);
            let (dw, dh) = ((fw * s).round() as i32, (fh * s).round() as i32);
            rects.push(((w - dw) / 2, (h - dh) / 2, dw, dh));
        }
        0 => rects.push(((w - iw as i32) / 2, (h - ih as i32) / 2, iw as i32, ih as i32)),
        1 if (w as i64 / iw.max(1) as i64 + 1) * (h as i64 / ih.max(1) as i64 + 1) > 4096 => {
            // слишком мелкая картинка для плитки — просто растягиваем
            rects.push((0, 0, w, h));
        }
        1 => {
            let mut y = 0;
            while y < h {
                let mut x = 0;
                while x < w {
                    rects.push((x, y, iw as i32, ih as i32));
                    x += iw as i32;
                }
                y += ih as i32;
            }
        }
        22 => {
            // «на все экраны»: картинка заполняет весь рабочий стол, монитору достаётся его кусок
            let (vw, vh, ox, oy) = span;
            let s = (vw as f32 / fw).max(vh as f32 / fh);
            let (dw, dh) = ((fw * s).round() as i32, (fh * s).round() as i32);
            rects.push(((vw - dw) / 2 - ox, (vh - dh) / 2 - oy, dw, dh));
        }
        _ => {
            // заполнить
            let s = (sw / fw).max(sh / fh);
            let (dw, dh) = ((fw * s).round() as i32, (fh * s).round() as i32);
            rects.push(((w - dw) / 2, (h - dh) / 2, dw, dh));
        }
    }
    rects
}

/// Рисует картинку в DC размером w×h так же, как Windows раскладывает обои.
/// `span` — для режима «на все экраны»: (ширина и высота всего рабочего стола, сдвиг монитора от его угла).
///
/// Про память. Пока идёт рисование, GDI+ держит всю картинку раскодированной — по 4 байта на точку
/// исходника (8K — 133 МБ; у PNG сверх того ещё 3 байта на точку и сам файл), плюс наш холст монитора.
/// Это и есть пик; после вызова всё возвращается системе. Мониторы собираются по одному, так что пик
/// от их числа не зависит. Уменьшить пик можно только иначе масштабируя. Рисование холста полосами
/// (GDI+ тогда раскодирует картинку кусками, пик падает в несколько раз) проверено: точки выходят
/// другими — при «заполнить» и «вписать» до 3% байтов отличаются на 1–2 единицы, при «по центру»
/// и «плитке» отличий намного больше. Уменьшение картинки ещё при раскодировании — это уже два
/// масштабирования вместо одного, точки тоже другие. А фон обязан совпадать с прежним до байта:
/// это стережёт тест background_pixels_match_the_reference. Заранее привести картинку к 32 битам
/// (GdipCloneBitmapArea) точек не меняет, но пик от этого только растёт — тоже проверено.
// SAFETY: вызывающий передаёт живой контекст GDI (dc). Объекты GDI+ (картинка, холст, правила краёв)
// создаются здесь, перед использованием проверяются на успех и удаляются здесь же по одному разу;
// строка с путём — UTF-16 с нулём на конце и живёт до конца вызова.
unsafe fn draw_image(dc: HDC, path: &Path, w: i32, h: i32, style: u32, span: (i32, i32, i32, i32)) -> Result<(), String> {
    // декодирование JPG/PNG/BMP силами Windows; GDI+ общая на всю программу и не выгружается (см. gdip)
    let gp = gdip::get()?;
    let mut result = Err("не удалось открыть картинку".to_string());
    let mut img: G = std::ptr::null_mut();
    if (gp.image_from_file)(wide(&path.display().to_string()).as_ptr(), &mut img) == 0 && !img.is_null() {
        let (mut iw, mut ih) = (0u32, 0u32);
        (gp.image_width)(img, &mut iw);
        (gp.image_height)(img, &mut ih);
        let mut g: G = std::ptr::null_mut();
        if iw > 0 && ih > 0 && (gp.from_hdc)(dc, &mut g) == 0 {
            (gp.interp)(g, 7); // HighQualityBicubic
            (gp.pixel_offset)(g, 2); // HighQuality
            let mut attr: G = std::ptr::null_mut();
            (gp.attr_new)(&mut attr);
            if !attr.is_null() {
                (gp.attr_wrap)(attr, 3, 0, 0); // TileFlipXY — без светлой каймы по краям
            }
            let mut ok = true;
            for (x, y, dw, dh) in place_rects(style, (w, h), (iw, ih), span) {
                let none = std::ptr::null_mut(); // без обратного вызова для прерывания рисования
                ok &= (gp.draw_image_part)(g, img, x, y, dw, dh, 0, 0, iw as i32, ih as i32, 2, attr, none, none) == 0;
            }
            if !attr.is_null() {
                (gp.del_attr)(attr);
            }
            (gp.del_graphics)(g);
            result = if ok {
                Ok(())
            } else {
                Err("GDI+ не смог нарисовать картинку".into())
            };
        }
        (gp.del_image)(img);
    }
    result
}

/// Что собрать для одного монитора.
struct Job<'a> {
    i: usize, // номер монитора
    w: i32,   // его размер
    h: i32,
    span: (i32, i32, i32, i32), // для «на все экраны»: размер всего рабочего стола и сдвиг монитора
    path: &'a Option<PathBuf>,  // обои этого монитора (None — только цвет фона)
    key: &'a str,               // ключ, под которым фон будет считаться готовым
}

/// Собирает фон под текущие обои для каждого монитора (только там, где он устарел). Выполняется в фоновом потоке.
/// Возвращает битовую маску мониторов, у которых фон поменялся.
pub fn build(cache: &Path, mons: &[RECT]) -> Result<usize, String> {
    let _com = crate::wallpaper::ComGuard::new();
    let src = current_source();
    let paths = wallpapers_for(mons, &src);
    // общий прямоугольник всех мониторов — для режима «на все экраны»
    let vs = mons.iter().fold(
        mons.first().copied().unwrap_or(RECT {
            left: 0,
            top: 0,
            right: 1,
            bottom: 1,
        }),
        |a, r| RECT {
            left: a.left.min(r.left),
            top: a.top.min(r.top),
            right: a.right.max(r.right),
            bottom: a.bottom.max(r.bottom),
        },
    );
    let mut changed = 0usize;
    for (i, r) in mons.iter().enumerate() {
        let key = key_of(&paths[i], &src, r);
        if key_matches(cache, i, &key) {
            continue;
        }
        let span = (vs.right - vs.left, vs.bottom - vs.top, r.left - vs.left, r.top - vs.top);
        let job = Job {
            i,
            w: r.right - r.left,
            h: r.bottom - r.top,
            span,
            path: &paths[i],
            key: &key,
        };
        match build_one(cache, &src, &job) {
            Ok(()) => changed |= 1 << i.min(31),
            Err(e) => log(&format!("фон монитора {} не собран: {e}", i + 1)),
        }
    }
    // старые файлы от мониторов, которых больше нет
    for i in mons.len()..8 {
        let _ = std::fs::remove_file(file_for(cache, i));
        let _ = std::fs::remove_file(prev_for(cache, i));
        let _ = std::fs::remove_file(key_file(cache, i));
    }
    let _ = std::fs::remove_file(cache.join("bg.raw"));
    let _ = std::fs::remove_file(cache.join("bg.key"));
    Ok(changed)
}

fn build_one(cache: &Path, src: &Source, job: &Job) -> Result<(), String> {
    let (w, h) = (job.w, job.h);
    // ниже по этим числам считается длина буфера точек — нулевой и «вывернутый» размер отсекаем сразу
    if w <= 0 || h <= 0 {
        return Err("у монитора нулевой размер".into());
    }
    // SAFETY: контекст и картинка в памяти создаются здесь и здесь же освобождаются (на всех путях).
    // BITMAPINFO — простая структура из чисел: нули корректны, размер заголовка выставлен.
    // `bits` — адрес точек картинки bmp: их ровно w*h по 4 байта (высота задана отрицательной — строки
    // идут сверху вниз; w и h положительны — проверено выше). Срез px живёт только до записи файла,
    // а картинка удаляется после неё. GdiFlush перед чтением точек дожидается конца рисования.
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bmp.is_null() {
            DeleteDC(dc);
            return Err("не хватило памяти под фон".into());
        }
        let old = SelectObject(dc, bmp as _);
        // сначала заливаем цветом фона Windows
        let brush = CreateSolidBrush(src.color);
        FillRect(
            dc,
            &RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            brush,
        );
        DeleteObject(brush as _);
        let drawn = match job.path {
            Some(p) => draw_image(dc, p, w, h, src.style, job.span),
            None => Ok(()),
        };
        GdiFlush();
        let res = match drawn {
            Ok(()) => {
                let px = std::slice::from_raw_parts(bits as *const u8, w as usize * h as usize * 4);
                store(cache, job.i, w, h, px, job.key).map_err(|e| e.to_string())
            }
            Err(e) => Err(e),
        };
        SelectObject(dc, old);
        DeleteObject(bmp as _);
        DeleteDC(dc);
        if let Err(e) = &res {
            log(&format!("фон не собран: {e}"));
        }
        res
    }
}

/// Записывает файл фона: заголовок и точки w×h (по 4 байта на точку, строки сверху вниз).
fn write_raw(file: &Path, w: i32, h: i32, px: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(file)?;
    f.write_all(MAGIC)?;
    f.write_all(&w.to_le_bytes())?;
    f.write_all(&h.to_le_bytes())?;
    f.write_all(px)
}

/// Кладёт готовый фон монитора `i` на место: сначала пишет во временный файл (читатель не увидит
/// половину картинки), прежний фон откладывает, новый переименовывает и записывает его ключ.
fn store(cache: &Path, i: usize, w: i32, h: i32, px: &[u8], key: &str) -> std::io::Result<()> {
    let tmp = cache.join(format!("bg-{i}.raw.part"));
    write_raw(&tmp, w, h, px)?;
    // старый фон не удаляем, а откладываем — с него пойдёт анимация перехода
    let cur = file_for(cache, i);
    if cur.is_file() {
        let _ = std::fs::rename(&cur, prev_for(cache, i));
    }
    std::fs::rename(&tmp, cur)?;
    std::fs::write(key_file(cache, i), key)
}

/// Размеры из заголовка правдоподобны и файл действительно такого размера (не битый).
fn sane_size(f: &std::fs::File, bw: i32, bh: i32) -> bool {
    (1..=32768).contains(&bw)
        && (1..=32768).contains(&bh)
        && f.metadata().map(|m| m.len() >= HEADER + bw as u64 * bh as u64 * 4).unwrap_or(false)
}

/// Читает из файла фона прямоугольник (x, y, w, h) в буфер BGRA (строки сверху вниз).
pub fn read_rect(file: &Path, x: i32, y: i32, w: i32, h: i32, out: &mut [u32]) -> bool {
    let Some((mut f, bw, bh)) = open_raw(file) else { return false };
    // w и h проверяем до умножения, а площадь считаем в u64: в i32 большие числа переполнились бы
    if w <= 0 || h <= 0 || (out.len() as u64) < w as u64 * h as u64 {
        return false;
    }
    // что вылезло за край экрана, заполняем крайними точками (для размытия и оценки яркости это честнее нулей)
    let cx0 = x.max(0);
    let cx1 = (x as i64 + w as i64).min(bw as i64) as i32;
    if cx0 >= cx1 {
        out[..w as usize * h as usize].fill(0); // прямоугольник целиком за краем
        return true;
    }
    let n = (cx1 - cx0) as usize;
    let off = (cx0 - x) as usize;
    let mut row = vec![0u8; n * 4];
    for (r, dst) in out.chunks_exact_mut(w as usize).take(h as usize).enumerate() {
        let sy = (y as i64 + r as i64).clamp(0, bh as i64 - 1) as u64;
        let pos = HEADER + (sy * bw as u64 + cx0 as u64) * 4;
        if f.seek(SeekFrom::Start(pos)).is_err() || f.read_exact(&mut row).is_err() {
            return false;
        }
        for i in 0..n {
            dst[off + i] = u32::from_le_bytes([row[i * 4], row[i * 4 + 1], row[i * 4 + 2], 0]);
        }
        let (first, last) = (dst[off], dst[off + n - 1]);
        dst[..off].fill(first);
        dst[off + n..].fill(last);
    }
    true
}

/// Сколько под текстом светлых и тёмных точек (доли от 0 до 1) — по каждой 4-й точке.
pub fn luma_split(file: &Path, x: i32, y: i32, w: i32, h: i32) -> Option<(f32, f32)> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut buf = vec![0u32; w as usize * h as usize];
    if !read_rect(file, x, y, w, h, &mut buf) {
        return None;
    }
    let (mut light, mut dark, mut n) = (0u32, 0u32, 0u32);
    for row in buf.chunks(w as usize).step_by(4) {
        for p in row.iter().step_by(4) {
            let (r, g, b) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
            let l = (r * 299 + g * 587 + b * 114) / 1000;
            if l > 165 {
                light += 1;
            } else if l < 90 {
                dark += 1;
            }
            n += 1;
        }
    }
    if n == 0 {
        None
    } else {
        Some((light as f32 / n as f32, dark as f32 / n as f32))
    }
}

/// Уменьшенная копия фона монитора (для окна настроек): берём по 2×2 точки на пиксель.
pub fn thumbnail(file: &Path, tw: i32, th: i32) -> Option<Vec<u32>> {
    if tw <= 0 || th <= 0 {
        return None;
    }
    let (mut f, bw, bh) = open_raw(file)?;
    if tw > 16384 || th > 16384 {
        return None;
    }
    let mut out = vec![0u32; (tw * th) as usize];
    let mut rows = [vec![0u8; (bw * 4) as usize], vec![0u8; (bw * 4) as usize]];
    for y in 0..th {
        for (k, row) in rows.iter_mut().enumerate() {
            let sy = (((y as f32 + 0.25 + 0.5 * k as f32) * bh as f32 / th as f32) as i32).clamp(0, bh - 1);
            f.seek(SeekFrom::Start(HEADER + sy as u64 * bw as u64 * 4)).ok()?;
            f.read_exact(row).ok()?;
        }
        for x in 0..tw {
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for row in &rows {
                for dx in [0.25f32, 0.75] {
                    let sx = (((x as f32 + dx) * bw as f32 / tw as f32) as i32).clamp(0, bw - 1) as usize * 4;
                    b += row[sx] as u32;
                    g += row[sx + 1] as u32;
                    r += row[sx + 2] as u32;
                }
            }
            out[(y * tw + x) as usize] = 0xFF00_0000 | ((r / 4) << 16) | ((g / 4) << 8) | (b / 4);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
