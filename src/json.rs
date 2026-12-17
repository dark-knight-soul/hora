// Общий разбор JSON: ответы серверов (погода, Wallhaven, GitHub) и файлы project.json.
//
// Это не полная библиотека, а маленький «искатель значений»: достать по ключу число, строку, массив
// или вложенный объект. Раньше каждый модуль искал в тексте подстроку вроде «"path":"» — и ломался
// от пробела после двоеточия или от того же слова внутри чужого значения. Здесь текст читается
// по правилам JSON, и правила одни на всех:
//   - пробелы, табуляции и переводы строк между знаками не мешают;
//   - ключ — только то, что стоит на месте ключа: то же слово внутри строки-значения ключом не считается;
//   - на любом мусоре ответ «ничего нет» (None или пустой список), а не падение: нет unwrap, нет
//     обращений по номеру без проверки, а вложенность обходится не глубже MAX_DEPTH;
//   - оборванный ответ: всё, что успело прийти целиком, читается; оборванная строка значением
//     не считается (половина адреса — не адрес); объект и массив без закрывающей скобки читаются
//     до конца текста; число в самом конце текста считается целым;
//   - пределы: текст не длиннее MAX_LEN, значений за один вопрос не больше MAX_ITEMS.
//
// «Значение» здесь — кусок исходного текста (например `{"a":1}`, `"слово"`, `12.5`): память под копии
// не берётся, пока не попросили строку.

/// Самый длинный текст, который разбираем. Ответы серверов не больше 4 МБ (http::get_text), а битые
/// байты при чтении превращаются в знак-заглушку и могут утроить длину. Длиннее — не наш ответ.
const MAX_LEN: usize = 16 << 20;

/// Глубже этого во вложенные объекты и массивы не заглядываем (у настоящих ответов глубина 3–5).
/// Так поиск «на любой глубине» не может переполнить стек на тексте из одних скобок.
const MAX_DEPTH: usize = 32;

/// Больше стольких значений за один вопрос не отдаём (элементов массива, ключей объекта, находок).
const MAX_ITEMS: usize = 4096;

// ---------------- чтение по ключу ----------------

/// Значение ключа `key` в объекте `json` — только среди его собственных ключей, не во вложенных.
/// Ключ встретился дважды — берётся первый.
pub fn get<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    Items::of(root(json), b'{').find(|(k, _)| key_is(k, key)).map(|(_, v)| v)
}

/// Число по ключу. Строка с числом внутри, null, «не число» и бесконечность — None.
pub fn number(json: &str, key: &str) -> Option<f64> {
    as_number(get(json, key)?)
}

/// Строка по ключу, с раскодированием `\"`, `\\`, `\n`, `\uXXXX` и остального (см. as_string).
pub fn string(json: &str, key: &str) -> Option<String> {
    as_string(get(json, key)?)
}

/// Вложенный объект по ключу — как текст, в котором можно искать дальше теми же функциями.
pub fn object<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    get(json, key).filter(|v| v.starts_with('{'))
}

/// Элементы массива по ключу (каждый — значение). Ключа нет или под ним не массив — пусто.
pub fn array<'a>(json: &'a str, key: &str) -> Vec<&'a str> {
    let items = get(json, key).map(|v| Items::of(v, b'['));
    items.map(|it| it.map(|(_, v)| v).collect()).unwrap_or_default()
}

/// Массив чисел по ключу. Обрывается на первом «не числе» (например, null): если такой элемент
/// просто пропустить, остальные съедут на одно место (у погоды — на один день).
pub fn numbers(json: &str, key: &str) -> Vec<f64> {
    array(json, key).into_iter().map_while(as_number).collect()
}

/// Массив строк по ключу. Как и у чисел, обрывается на первом элементе, который не строка.
pub fn strings(json: &str, key: &str) -> Vec<String> {
    array(json, key).into_iter().map_while(as_string).collect()
}

// ---------------- поиск на любой глубине ----------------

/// Все значения ключа `key` во всём тексте: в самом объекте (или массиве) и во всех вложенных,
/// в порядке, в котором они записаны.
pub fn find_all<'a>(json: &'a str, key: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    walk(root(json), key, 0, &mut out);
    out
}

/// Все строковые значения ключа `key` на любой глубине (значения другого вида пропускаются).
pub fn all_strings(json: &str, key: &str) -> Vec<String> {
    find_all(json, key).into_iter().filter_map(as_string).collect()
}

fn walk<'a>(value: &'a str, key: &str, depth: usize, out: &mut Vec<&'a str>) {
    if depth >= MAX_DEPTH {
        return;
    }
    let open = match value.as_bytes().first() {
        Some(&c @ (b'{' | b'[')) => c,
        _ => return,
    };
    for (k, v) in Items::of(value, open) {
        if out.len() >= MAX_ITEMS {
            return;
        }
        if open == b'{' && key_is(k, key) {
            out.push(v);
        }
        walk(v, key, depth + 1, out);
    }
}

// ---------------- значение → число или строка ----------------

/// Значение как число. Только запись из цифр, знака, точки и степени («12», «-0.5», «1e3»):
/// слова «inf» и «nan» числами не считаются, слишком большое число (бесконечность) — тоже.
pub fn as_number(value: &str) -> Option<f64> {
    let plain = !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E'));
    if !plain {
        return None;
    }
    value.parse().ok().filter(|v: &f64| v.is_finite())
}

/// Значение как целое неотрицательное число: только цифры («12»). Минус, дробь, степень и число,
/// которое не помещается в u64, — None.
pub fn as_uint(value: &str) -> Option<u64> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// Значение как строка: снимает кавычки и раскодирует `\"`, `\\`, `\/`, `\n`, `\t`, `\r`, `\b`, `\f`
/// и `\uXXXX` (значки вроде 🌧 записываются двумя «половинками» подряд — они собираются в один знак).
/// Половинка без пары и код не из четырёх шестнадцатеричных цифр пропадают, не портя соседей;
/// незнакомое `\x` даёт сам знак «x». Не строка или строка без закрывающей кавычки — None.
pub fn as_string(value: &str) -> Option<String> {
    if value.len() > MAX_LEN {
        return None;
    }
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            // кавычка без обратной косой внутри — это уже не одна строка
            '"' => return None,
            // обратная косая в самом конце «съела» бы закрывающую кавычку — строка не закрыта
            '\\' => match chars.next()? {
                'u' => push_escaped_char(&mut chars, &mut out),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                other => out.push(other),
            },
            _ => out.push(c),
        }
    }
    Some(out)
}

/// Знак после `\u`: четыре шестнадцатеричные цифры, а для знаков за пределами основной таблицы —
/// две такие записи подряд (старшая и младшая «половинки»).
fn push_escaped_char(chars: &mut std::str::Chars, out: &mut String) {
    match hex4(chars) {
        Some(hi @ 0xD800..=0xDBFF) => {
            // младшую половинку ищем на копии: если её нет, то, что шло следом, читается как обычно
            let mut ahead = chars.clone();
            if ahead.next() == Some('\\') && ahead.next() == Some('u') {
                if let Some(lo @ 0xDC00..=0xDFFF) = hex4(&mut ahead) {
                    out.extend(char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)));
                    *chars = ahead;
                }
            }
        }
        // одинокая младшая половинка — не знак: from_u32 вернёт None, и она пропадёт
        Some(code) => out.extend(char::from_u32(code)),
        None => {}
    }
}

/// Четыре шестнадцатеричные цифры после `\u` (забирает до четырёх знаков, даже если это не цифры).
fn hex4(chars: &mut std::str::Chars) -> Option<u32> {
    let hex: String = chars.by_ref().take(4).collect();
    if hex.len() != 4 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(&hex, 16).ok()
}

// ---------------- обход текста ----------------
//
// Обход идёт по байтам. Все знаки разметки JSON (кавычки, скобки, запятая, двоеточие, пробелы) —
// однобайтовые, а байты многобайтовых букв с ними не совпадают, поэтому границы найденных кусков
// всегда приходятся на границы букв. На всякий случай куски всё равно берутся через `get`: при
// ошибке в расчётах получится «ничего нет», а не падение.

/// Текст, с которого начинается разбор: без пробелов и метки порядка байтов в начале.
/// Слишком длинный текст не разбираем вовсе.
fn root(json: &str) -> &str {
    if json.len() > MAX_LEN {
        return "";
    }
    json.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// Ключ `raw` (как он записан в тексте, в кавычках) — это `key`?
fn key_is(raw: &str, key: &str) -> bool {
    match raw.get(1..raw.len().saturating_sub(1)) {
        // обычный случай: в ключе нет обратных косых — сравниваем как есть, без копии
        Some(inner) if !inner.contains('\\') => inner == key,
        _ => as_string(raw).is_some_and(|k| k == key),
    }
}

/// Номер первого байта начиная с `i`, который не пробел (может оказаться за концом текста).
fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

/// Где кончается строка, открытая кавычкой в позиции `start`: номер байта сразу за закрывающей
/// кавычкой. None — строка не закрыта.
fn string_end(b: &[u8], start: usize) -> Option<usize> {
    let mut i = start.checked_add(1)?;
    loop {
        match b.get(i)? {
            b'"' => return Some(i + 1),
            // знак после обратной косой — часть строки, даже если это кавычка
            b'\\' => i = i.checked_add(2)?,
            _ => i += 1,
        }
    }
}

/// Где кончается объект или массив, открытый скобкой в позиции `start`. Считает скобки без рекурсии,
/// поэтому глубина вложенности здесь не важна. Закрывающей скобки нет (ответ оборван) — конец текста.
fn container_end(b: &[u8], start: usize) -> usize {
    let (mut depth, mut i) = (0usize, start);
    while let Some(c) = b.get(i) {
        match c {
            // скобки внутри строк — просто буквы
            b'"' => match string_end(b, i) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None => return b.len(),
            },
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// Где кончается значение, которое начинается в позиции `start`. None — значения там нет
/// (конец текста, запятая, закрывающая скобка) или это строка без закрывающей кавычки.
fn value_end(b: &[u8], start: usize) -> Option<usize> {
    match b.get(start)? {
        b'"' => string_end(b, start),
        b'{' | b'[' => Some(container_end(b, start)),
        // число, true, false, null — или мусор: до первого знака разметки
        _ => {
            let stop = |c: &u8| matches!(c, b',' | b'}' | b']' | b':' | b'"' | b'{' | b'[' | b' ' | b'\t' | b'\n' | b'\r');
            let n = b.get(start..)?.iter().take_while(|c| !stop(c)).count();
            (n > 0).then_some(start + n)
        }
    }
}

/// Обход содержимого объекта или массива: значения по одному, у объекта — вместе с ключом
/// (ключ — как записан, в кавычках; у массива ключ пустой).
struct Items<'a> {
    text: &'a str,
    pos: usize,
    keyed: bool,
    left: usize,
}

impl<'a> Items<'a> {
    /// `value` — объект или массив целиком; если он начинается не со скобки `open`, обход пуст.
    fn of(value: &'a str, open: u8) -> Items<'a> {
        let fits = value.as_bytes().first() == Some(&open);
        Items {
            text: value,
            pos: 1,
            keyed: open == b'{',
            left: if fits { MAX_ITEMS } else { 0 },
        }
    }

    fn step(&mut self) -> Option<(&'a str, &'a str)> {
        if self.left == 0 {
            return None;
        }
        let b = self.text.as_bytes();
        let mut i = skip_ws(b, self.pos);
        // запятые между значениями просто пропускаем: лишняя запятая — не повод бросать разбор
        while b.get(i) == Some(&b',') {
            i = skip_ws(b, i + 1);
        }
        let mut key = "";
        if self.keyed {
            if b.get(i) != Some(&b'"') {
                return None; // закрывающая скобка, конец текста или мусор на месте ключа
            }
            let end = string_end(b, i)?;
            key = self.text.get(i..end)?;
            i = skip_ws(b, end);
            if b.get(i) != Some(&b':') {
                return None;
            }
            i = skip_ws(b, i + 1);
        }
        let end = value_end(b, i)?;
        let value = self.text.get(i..end)?;
        self.pos = end;
        self.left -= 1;
        Some((key, value))
    }
}

impl<'a> Iterator for Items<'a> {
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let item = self.step();
        if item.is_none() {
            // после первой неудачи обход закончен: дальше в тексте может быть что угодно
            self.left = 0;
        }
        item
    }
}

#[cfg(test)]
mod tests;
