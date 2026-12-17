// Тесты разбора JSON: ответы Wallhaven, погоды, поиска городов и GitHub — целые, оборванные и испорченные.
use super::*;

/// Ответ вроде настоящих: вложенные объекты, массивы, строки с кавычками и не-латиницей.
const SAMPLE: &str = concat!(
    r#"{"tag":"v1.2.3","count":12,"ratio":-0.5,"ok":true,"none":null,"#,
    r#""name":"Кафе \"Плов\" 🌧","meta":{"last_page":7,"tag":"внутри"},"#,
    r#""days":[4.1,2.0,-0.5],"words":["один","two"],"#,
    r#""items":[{"path":"https:\/\/a\/1.jpg","id":1},{"path":"https:\/\/a\/2.png","id":2}]}"#,
);

/// Свой простой генератор «случайных» чисел: тесты должны идти одинаково при каждом запуске.
struct Xor(u64);

impl Xor {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Все вопросы к тексту разом: на мусоре важно только, что ни один не падает и не зависает.
fn ask_everything(text: &str) {
    for key in ["tag", "name", "meta", "days", "words", "items", "path", "a", ""] {
        let _ = get(text, key);
        let _ = number(text, key);
        let _ = string(text, key);
        let _ = array(text, key);
        let _ = numbers(text, key);
        let _ = strings(text, key);
        let _ = all_strings(text, key);
        if let Some(inner) = object(text, key) {
            let _ = number(inner, "last_page");
        }
        assert!(find_all(text, key).len() <= MAX_ITEMS);
    }
    let _ = as_number(text);
    let _ = as_uint(text);
    let _ = as_string(text);
}

#[test]
fn values_by_key() {
    assert_eq!(string(SAMPLE, "tag").as_deref(), Some("v1.2.3"));
    assert_eq!(number(SAMPLE, "count"), Some(12.0));
    assert_eq!(number(SAMPLE, "ratio"), Some(-0.5));
    assert_eq!(get(SAMPLE, "ok"), Some("true"));
    assert_eq!(get(SAMPLE, "none"), Some("null"));
    assert_eq!(string(SAMPLE, "name").as_deref(), Some("Кафе \"Плов\" 🌧"));
    assert_eq!(numbers(SAMPLE, "days"), [4.1, 2.0, -0.5]);
    assert_eq!(strings(SAMPLE, "words"), ["один", "two"]);
    // вложенный объект — текст, в котором ищут дальше
    let meta = object(SAMPLE, "meta").unwrap();
    assert_eq!(meta, r#"{"last_page":7,"tag":"внутри"}"#);
    assert_eq!(number(meta, "last_page"), Some(7.0));
    assert_eq!(string(meta, "tag").as_deref(), Some("внутри"));
    // элементы массива — тоже значения
    let items = array(SAMPLE, "items");
    assert_eq!(items.len(), 2);
    assert_eq!(string(items[1], "path").as_deref(), Some("https://a/2.png"));
    assert_eq!(number(items[1], "id"), Some(2.0));
}

#[test]
fn missing_keys_and_wrong_kinds() {
    assert_eq!(get(SAMPLE, "нет"), None);
    // похожие ключи — другие ключи; регистр важен
    for key in ["ta", "tags", "Tag", "TAG", " tag", ""] {
        assert_eq!(get(SAMPLE, key), None, "«{key}»");
    }
    // значение не того вида: число вместо строки и наоборот
    assert_eq!(string(SAMPLE, "count"), None);
    assert_eq!(number(SAMPLE, "tag"), None);
    assert_eq!(number(SAMPLE, "none"), None);
    assert_eq!(number(SAMPLE, "ok"), None);
    assert_eq!(object(SAMPLE, "days"), None);
    assert_eq!(object(SAMPLE, "tag"), None);
    assert!(array(SAMPLE, "meta").is_empty());
    assert!(array(SAMPLE, "tag").is_empty());
    assert!(numbers(SAMPLE, "words").is_empty());
    assert!(strings(SAMPLE, "days").is_empty());
}

#[test]
fn get_looks_only_at_own_keys() {
    // last_page и path лежат глубже — у самого объекта таких ключей нет
    assert_eq!(get(SAMPLE, "last_page"), None);
    assert_eq!(get(SAMPLE, "path"), None);
    // у самого объекта и у вложенного есть ключ tag: get берёт свой
    assert_eq!(string(SAMPLE, "tag").as_deref(), Some("v1.2.3"));
    // ключ записан дважды — берётся первый
    assert_eq!(number(r#"{"a":1,"a":2}"#, "a"), Some(1.0));
}

#[test]
fn find_all_looks_everywhere_in_order() {
    assert_eq!(all_strings(SAMPLE, "tag"), ["v1.2.3", "внутри"]);
    assert_eq!(all_strings(SAMPLE, "path"), ["https://a/1.jpg", "https://a/2.png"]);
    assert_eq!(find_all(SAMPLE, "last_page"), ["7"]);
    assert_eq!(find_all(SAMPLE, "id"), ["1", "2"]);
    // значения не-строки all_strings пропускает, а разбор идёт дальше и глубже
    assert_eq!(
        all_strings(r#"{"t":null,"in":{"t":"x"},"t":5,"arr":[{"t":"y"},{"t":["z"]}]}"#, "t"),
        ["x", "y"]
    );
    // текст может начинаться и с массива
    assert_eq!(all_strings(r#"[{"u":"a"},{"u" :"b"},{"u": "c"}]"#, "u"), ["a", "b", "c"]);
    assert!(find_all(SAMPLE, "нет").is_empty());
    assert!(find_all("", "a").is_empty());
}

#[test]
fn spaces_and_line_breaks_do_not_matter() {
    let pretty = "\u{feff} \r\n{\n\t\"tag\" :\t\"v1\" ,\r\n  \"n\"\n:\n 5 ,\n \"arr\" : [ 1 ,\n 2 , 3 ] ,\n \"o\" : { \"k\" : \"v\" }\n}\n";
    assert_eq!(string(pretty, "tag").as_deref(), Some("v1"));
    assert_eq!(number(pretty, "n"), Some(5.0));
    assert_eq!(numbers(pretty, "arr"), [1.0, 2.0, 3.0]);
    assert_eq!(object(pretty, "o").and_then(|o| string(o, "k")).as_deref(), Some("v"));
    assert_eq!(all_strings(pretty, "k"), ["v"]);
    // и совсем без пробелов — то же самое
    let tight = r#"{"tag":"v1","n":5,"arr":[1,2,3],"o":{"k":"v"}}"#;
    assert_eq!((string(tight, "tag"), number(tight, "n")), (Some("v1".into()), Some(5.0)));
    assert_eq!(numbers(tight, "arr"), [1.0, 2.0, 3.0]);
}

#[test]
fn a_word_inside_a_value_is_not_a_key() {
    // описание выпуска пишет человек: в нём могут стоять и кавычки, и слова «tag», и ссылки
    let j = concat!(
        r#"{"label":"tag","body":"see \"tag\": \"v9.9.9\", {\"tag\":\"v8\"} ]}","#,
        r#""tag":"v0.9.0","note":"tag"}"#
    );
    assert_eq!(string(j, "tag").as_deref(), Some("v0.9.0"));
    assert_eq!(all_strings(j, "tag"), ["v0.9.0"]);
    assert_eq!(string(j, "body").as_deref(), Some(r#"see "tag": "v9.9.9", {"tag":"v8"} ]}"#));
    assert!(all_strings(r#"{"label":"tag","other":"v2"}"#, "tag").is_empty());
    // скобки и запятые внутри строк разбор не сбивают
    assert_eq!(number(r#"{"s":"}],{[","n":3}"#, "n"), Some(3.0));
}

#[test]
fn string_escapes() {
    let s = |raw: &str| as_string(&format!("\"{raw}\""));
    assert_eq!(s("").as_deref(), Some(""));
    assert_eq!(s(r#"a\"b\\c\/d"#).as_deref(), Some(r#"a"b\c/d"#));
    assert_eq!(s(r"1\n2\t3\r4\b5\f6").as_deref(), Some("1\n2\t3\r4\u{8}5\u{c}6"));
    assert_eq!(s(r"\u0422\u0430\u0448").as_deref(), Some("Таш"));
    assert_eq!(s(r"Z\u00fcrich \u00FC").as_deref(), Some("Zürich ü"));
    // незнакомая запись после обратной косой — сам знак
    assert_eq!(s(r"\q\ё").as_deref(), Some("qё"));
    // код не из четырёх шестнадцатеричных цифр пропадает, соседи целы
    assert_eq!(s(r"A\u00zzB").as_deref(), Some("AB"));
    assert_eq!(s(r"A\u+041B").as_deref(), Some("AB"));
    assert_eq!(s(r"A\u12").as_deref(), Some("A"));
    assert_eq!(s(r"A\u").as_deref(), Some("A"));
    // ключ тоже может быть записан с обратными косыми
    assert_eq!(number(r#"{"a\"b":1,"\u043a\u043b\u044e\u0447":2}"#, "a\"b"), Some(1.0));
    assert_eq!(number(r#"{"a\"b":1,"\u043a\u043b\u044e\u0447":2}"#, "ключ"), Some(2.0));
}

#[test]
fn surrogate_pairs_become_one_char() {
    let s = |raw: &str| as_string(&format!("\"{raw}\""));
    assert_eq!(s(r"Rain \ud83c\udf27 City").as_deref(), Some("Rain \u{1F327} City"));
    // самый первый и самый последний знак, которые записываются парой
    assert_eq!(s(r"\ud800\udc00\udbff\udfff").as_deref(), Some("\u{10000}\u{10FFFF}"));
    // половинка без пары пропадает, то, что идёт за ней, читается как обычно
    assert_eq!(s(r"A\uD83CB").as_deref(), Some("AB"));
    assert_eq!(s(r"A\uDF27B").as_deref(), Some("AB"));
    assert_eq!(s(r"A\uD83C\u0042C").as_deref(), Some("ABC"));
    assert_eq!(s(r"A\uD83C\uD83C\uDF27").as_deref(), Some("A\u{1F327}"));
    assert_eq!(s(r"A\uD83C").as_deref(), Some("A"));
    assert_eq!(s(r"A\uD83C\u").as_deref(), Some("A"));
}

#[test]
fn not_a_string() {
    for bad in [
        "",
        "\"",
        "abc",
        "12",
        "null",
        r#""abc"#,
        r#"abc""#,
        r#""a\""#,
        r#""a"b""#,
        r#"{"a":"b"}"#,
        r#"["a"]"#,
        "\"\\",
    ] {
        assert_eq!(as_string(bad), None, "{bad:?}");
    }
    // строка без закрывающей кавычки значением не считается — и по ключу её нет
    assert_eq!(string(r#"{"a":"обор"#, "a"), None);
    assert_eq!(string(r#"{"a":"обор\"#, "a"), None);
    assert_eq!(string(r#"{"a":"обор\"}"#, "a"), None);
    assert!(all_strings(r#"{"a":"обор"#, "a").is_empty());
}

#[test]
fn numbers_plain_only() {
    for (text, want) in [
        ("0", 0.0),
        ("12", 12.0),
        ("-3", -3.0),
        ("+3", 3.0),
        ("4.25", 4.25),
        ("-0.0", 0.0),
        ("1.5e1", 15.0),
        ("-2E0", -2.0),
        ("5e+1", 50.0),
        ("2.5E-1", 0.25),
    ] {
        assert_eq!(as_number(text), Some(want), "{text}");
    }
    for bad in [
        "",
        "-",
        "+",
        ".",
        "e",
        "1.2.3",
        "1e999",
        "-1e999",
        "inf",
        "-inf",
        "nan",
        "NaN",
        "infinity",
        "0x10",
        "12 ",
        " 12",
        "1,5",
        "\"12\"",
        "null",
        "true",
        "двенадцать",
        "١٢",
    ] {
        assert_eq!(as_number(bad), None, "{bad:?}");
    }
    assert_eq!(number(r#"{"n":"12"}"#, "n"), None, "число в кавычках — строка");
    assert_eq!(number(r#"{"n":-}"#, "n"), None);
    assert_eq!(number(r#"{"n":1e999}"#, "n"), None, "бесконечность — не число");
}

#[test]
fn unsigned_integers() {
    assert_eq!(as_uint("0"), Some(0));
    assert_eq!(as_uint("12"), Some(12));
    assert_eq!(as_uint("18446744073709551615"), Some(u64::MAX));
    for bad in [
        "",
        "-1",
        "+1",
        "1.0",
        "1e3",
        "12 ",
        "\"12\"",
        "null",
        "18446744073709551616",
        "99999999999999999999999999",
    ] {
        assert_eq!(as_uint(bad), None, "{bad:?}");
    }
    // так wallpaper.rs достаёт номер последней страницы, где бы он ни лежал
    let page = |j: &str| find_all(j, "last_page").first().and_then(|v| as_uint(v));
    assert_eq!(page(r#"{"meta":{"current_page":3,"last_page":12,"total":0}}"#), Some(12));
    assert_eq!(page(r#"{"meta" : { "last_page" : 12 }}"#), Some(12));
    assert_eq!(page(r#"{"last_page":"12"}"#), None);
    assert_eq!(page(r#"{"last_page":-1}"#), None);
    assert_eq!(page(r#"{"last_page":"#), None);
    assert_eq!(page(r#"{"last_page":7"#), Some(7), "число в самом конце оборванного ответа");
}

#[test]
fn arrays_stop_at_the_first_wrong_element() {
    // пропуск посреди чисел: дальше не читаем, иначе остальные съехали бы на одно место
    assert_eq!(numbers(r#"{"a":[4.1,null,-0.5,1.3]}"#, "a"), [4.1]);
    assert_eq!(numbers(r#"{"a":[1,"2",3]}"#, "a"), [1.0]);
    assert_eq!(numbers(r#"{"a":[null,1]}"#, "a"), [0.0; 0]);
    assert_eq!(strings(r#"{"a":["x",5,"y"]}"#, "a"), ["x"]);
    assert_eq!(strings(r#"{"a":["x",["y"],"z"]}"#, "a"), ["x"]);
    // пустой массив и массив из одних пробелов
    assert!(array(r#"{"a":[]}"#, "a").is_empty());
    assert!(array("{\"a\":[ \n ]}", "a").is_empty());
    // элементы любого вида отдаются как есть
    assert_eq!(
        array(r#"{"a":[1,"s",{"k":[2]},[3,4],null]}"#, "a"),
        ["1", "\"s\"", "{\"k\":[2]}", "[3,4]", "null"]
    );
    // лишние запятые не мешают
    assert_eq!(numbers(r#"{"a":[1,,2,]}"#, "a"), [1.0, 2.0]);
}

#[test]
fn truncated_text_gives_what_arrived_whole() {
    // объект и массив без закрывающей скобки читаются до конца текста
    assert_eq!(numbers(r#"{"a":[4.1,2.0],"b":[-1.2,-3"#, "b"), [-1.2, -3.0]);
    let cut = r#"{"cur":{"t":3.4,"code":"#;
    let cur = object(cut, "cur").unwrap();
    assert_eq!((number(cur, "t"), number(cur, "code")), (Some(3.4), None));
    assert_eq!(object(r#"{"cur":{"#, "cur"), Some("{"));
    // первый адрес пришёл целиком, второй оборван — получаем только первый
    let cut = r#"{"data":[{"path":"https:\/\/a\/1.jpg"},{"path":"https:\/\/a\/fu"#;
    assert_eq!(all_strings(cut, "path"), ["https://a/1.jpg"]);
    // ключ есть, а значения нет
    for j in [r#"{"a":"#, r#"{"a""#, r#"{"a"}"#, r#"{"a":}"#, r#"{"a":,"b":1}"#, r#"{"a"#, "{"] {
        assert_eq!(get(j, "a"), None, "{j}");
        assert!(find_all(j, "a").is_empty(), "{j}");
    }
}

#[test]
fn every_prefix_is_safe() {
    // ответ оборвался в любом месте (в том числе посреди буквы — тогда чтение из сети ставит
    // на её месте знак-заглушку): никакой вопрос не падает
    let bytes = SAMPLE.as_bytes();
    for n in 0..=bytes.len() {
        let text = String::from_utf8_lossy(&bytes[..n]);
        ask_everything(&text);
        // то, что целиком лежит до обрыва, читается верно
        if n > SAMPLE.find(r#","count""#).unwrap() {
            assert_eq!(string(&text, "tag").as_deref(), Some("v1.2.3"), "первые {n} байт");
        }
    }
    // и с конца: текст без начала — мусор, но не падение
    for n in 0..bytes.len() {
        ask_everything(&String::from_utf8_lossy(&bytes[n..]));
    }
}

#[test]
fn garbage_is_nothing_not_a_crash() {
    for text in [
        "",
        " ",
        "null",
        "true",
        "12",
        "\"строка\"",
        "{",
        "}",
        "[",
        "]",
        "{}",
        "[]",
        "{{",
        "}}",
        "{]",
        "[}",
        "{:}",
        "{,}",
        "{\"\"}",
        "{\"\":}",
        ":",
        ",",
        "\"",
        "\\",
        "<html><body>502 Bad Gateway</body></html>",
        "\u{feff}",
        "\u{fffd}\u{fffd}\u{fffd}",
        "{\"a\":\u{fffd}}",
        "\0\0\0",
    ] {
        ask_everything(text);
        assert_eq!(get(text, "tag"), None, "{text:?}");
        assert!(find_all(text, "tag").is_empty(), "{text:?}");
    }
    // «случайные» байты: из них делается текст так же, как при чтении из сети
    let mut rng = Xor(0x2545_F491_4F6C_DD1D);
    let alphabet = b"{}[]\":,\\ \n\t0123456789.-eEu\xD0\xA2\xF0\x9F\x8C\xA7tagnullabc";
    for i in 0..5000 {
        let len = (rng.next() % if i % 20 == 0 { 2000 } else { 80 }) as usize;
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                let r = rng.next();
                // чаще — знаки разметки (так разбор заходит глубже), иногда — любой байт
                if r.is_multiple_of(8) {
                    (r >> 16) as u8
                } else {
                    alphabet[(r >> 16) as usize % alphabet.len()]
                }
            })
            .collect();
        ask_everything(&String::from_utf8_lossy(&bytes));
    }
}

#[test]
fn only_brackets_and_deep_nesting() {
    // сто тысяч открывающих скобок: поиск на любой глубине не уходит в рекурсию глубже MAX_DEPTH
    for unit in ["[", "{", "{\"a\":", "[{\"a\":", "]", "}", "[]", "{}"] {
        let text = unit.repeat(100_000);
        // (не ask_everything: поиск в глубину здесь проходит текст до MAX_DEPTH раз — хватит одного)
        assert!(find_all(&text, "a").len() <= MAX_DEPTH, "{unit}");
        let _ = (get(&text, "a"), string(&text, "a"), array(&text, "a"), numbers(&text, "a"));
    }
    // глубоко вложенное значение целиком пропускается (скобки считаются без рекурсии),
    // и ключ после него находится
    let deep = format!(r#"{{"deep":{}1{},"after":5}}"#, "[".repeat(50_000), "]".repeat(50_000));
    assert_eq!(number(&deep, "after"), Some(5.0));
    assert_eq!(get(&deep, "deep").map(str::len), Some(100_001));
    // вложенность в пределах MAX_DEPTH обходится целиком, глубже — уже нет
    let nest = |n: usize| format!("{}{}{}", "{\"a\":".repeat(n), "1", "}".repeat(n));
    assert_eq!(find_all(&nest(MAX_DEPTH), "a").len(), MAX_DEPTH);
    assert_eq!(find_all(&nest(MAX_DEPTH + 10), "a").len(), MAX_DEPTH);
}

#[test]
fn long_strings_and_the_length_limit() {
    // очень длинная строка (мегабайт, с кавычками внутри) читается целиком
    let long = "я\\\"".repeat(250_000);
    let text = format!(r#"{{"long":"{long}","after":1}}"#);
    assert_eq!(string(&text, "long").map(|s| s.len()), Some(250_000 * 3));
    assert_eq!(number(&text, "after"), Some(1.0));
    // а строка без конца — не значение, и разбор на ней не зависает
    let open = format!(r#"{{"long":"{}"#, "x".repeat(1_000_000));
    assert_eq!(string(&open, "long"), None);
    // текст длиннее предела не разбирается вовсе
    let pad = " ".repeat(MAX_LEN);
    let huge = format!(r#"{{"a":1,"pad":"{pad}"}}"#);
    assert!(huge.len() > MAX_LEN);
    assert_eq!(get(&huge, "a"), None);
    assert!(find_all(&huge, "a").is_empty());
    assert_eq!(as_string(&format!("\"{pad}x\"")), None);
    // ровно предел — ещё разбирается
    let fits = format!(r#"{{"a":1,"pad":"{}"}}"#, &pad[..MAX_LEN - 16]);
    assert_eq!(fits.len(), MAX_LEN);
    assert_eq!(number(&fits, "a"), Some(1.0));
}

#[test]
fn item_count_is_limited() {
    let many = format!("{{\"a\":[{}]}}", "1,".repeat(MAX_ITEMS + 500));
    assert_eq!(array(&many, "a").len(), MAX_ITEMS);
    assert_eq!(numbers(&many, "a").len(), MAX_ITEMS);
    let many = format!("[{}]", "{\"k\":\"v\"},".repeat(MAX_ITEMS + 500));
    assert_eq!(find_all(&many, "k").len(), MAX_ITEMS);
    // ключ за пределом у одного объекта уже не находится — это цена предела
    let wide = format!("{{{}\"last\":1}}", "\"k\":0,".repeat(MAX_ITEMS));
    assert_eq!(get(&wide, "last"), None);
}

// --- замены для update.rs и wallpaper.rs ---
// Эти три функции — ровно то, чем предлагается заменить самодельный разбор в update.rs
// (json_values) и wallpaper.rs (extract_paths, json_number). Ниже — ожидания из их собственных
// тестов: замена не должна поменять ни одного ответа.
fn json_values(json: &str, key: &str) -> Vec<String> {
    all_strings(json, key)
}

fn extract_paths(json: &str) -> Vec<String> {
    all_strings(json, "path")
}

fn json_number(json: &str, key: &str) -> Option<usize> {
    find_all(json, key)
        .first()
        .and_then(|v| as_uint(v))
        .and_then(|n| usize::try_from(n).ok())
}

#[test]
fn replacement_for_update_gives_the_same_answers() {
    assert_eq!(json_values(r#"{"tag_name" : "v1.2.3"}"#, "tag_name"), ["v1.2.3"]);
    assert_eq!(json_values("{\"tag_name\"\n\t:\r\n\t  \"v1.2.3\"\n}", "tag_name"), ["v1.2.3"]);
    assert_eq!(json_values(r#"{"tag_name":"v1.2.3"}"#, "tag_name"), ["v1.2.3"]);
    assert_eq!(json_values(r#"[{"u":"a"},{"u" :"b"},{"u": "c"}]"#, "u"), ["a", "b", "c"]);
    assert_eq!(json_values(r#"{"u":""}"#, "u"), [""]);
    assert!(json_values(r#"{"name":"v1.2.3"}"#, "tag_name").is_empty());
    assert!(json_values("", "tag_name").is_empty());
    assert_eq!(json_values(r#"{"u":"https:\/\/github.com\/a"}"#, "u"), ["https://github.com/a"]);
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
    assert_eq!(json_values(r#"{"label":"tag_name","tag_name":"v2.0.0"}"#, "tag_name"), ["v2.0.0"]);
    assert!(json_values(r#"{"label":"tag_name","other":"v2.0.0"}"#, "tag_name").is_empty());
    assert_eq!(
        json_values(r#"{"tag_name":null,"inner":{"tag_name":"v3.0.0"}}"#, "tag_name"),
        ["v3.0.0"]
    );
    assert!(json_values(r#"{"my_tag_name":"a","tag_name_2":"b","TAG_NAME":"c"}"#, "tag_name").is_empty());
    // кавычки и слова-ключи внутри описания выпуска ключами не считаются
    let j = concat!(
        r#"{"name":"Hora \"beta\"","#,
        r#""body":"see \"tag_name\": \"v9.9.9\", \"browser_download_url\": "#,
        r#"\"https://github.com/dark-knight-soul/hora/releases/download/v9.9.9/HoraSetup.exe\"","#,
        r#""tag_name":"v0.9.0"}"#
    );
    assert_eq!(json_values(j, "tag_name"), ["v0.9.0"]);
    assert!(json_values(j, "browser_download_url").is_empty());
    assert_eq!(json_values(j, "name"), ["Hora \"beta\""]);
}

#[test]
fn replacement_for_wallpaper_gives_the_same_answers() {
    let json = concat!(
        r#"{"data":[{"id":"ab12cd","short_path":"no","path":"https:\/\/w.wallhaven.cc\/full\/ab\/wallhaven-ab12cd.jpg","#,
        r#""thumbs":{"large":"https:\/\/th.wallhaven.cc\/lg\/ab\/ab12cd.jpg"}},"#,
        r#"{"id":"zz99","path":"https:\/\/w.wallhaven.cc\/full\/zz\/wallhaven-zz99.png"}],"#,
        r#""meta":{"current_page":1,"last_page":12}}"#
    );
    assert_eq!(
        extract_paths(json),
        [
            "https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpg",
            "https://w.wallhaven.cc/full/zz/wallhaven-zz99.png"
        ]
    );
    assert_eq!(json_number(json, "last_page"), Some(12));
    assert_eq!(
        extract_paths(r#"{"path":"https://w.wallhaven.cc/x.jpg"}"#),
        ["https://w.wallhaven.cc/x.jpg"]
    );
    // ответ оборвался посреди второго адреса — первый всё равно получаем
    let cut = r#"{"data":[{"path":"https:\/\/w.wallhaven.cc\/full\/ab\/wallhaven-ab12cd.jpg"},{"path":"https:\/\/w.wallhaven.cc\/fu"#;
    assert_eq!(extract_paths(cut), ["https://w.wallhaven.cc/full/ab/wallhaven-ab12cd.jpg"]);
    assert!(extract_paths(r#"{"data":[{"path":""#).is_empty());
    assert!(extract_paths(r#"{"data":[{"path":"#).is_empty());
    assert!(extract_paths(r#"{"data":[],"meta":{"last_page":1}}"#).is_empty());
    assert!(extract_paths("").is_empty());
    assert_eq!(extract_paths(r#"{"path":""}"#), [""]);
    // числа
    let json = r#"{"meta":{"current_page":3,"last_page":12,"per_page":24,"total":0}}"#;
    assert_eq!(json_number(json, "last_page"), Some(12));
    assert_eq!(json_number(json, "current_page"), Some(3));
    assert_eq!(json_number(json, "total"), Some(0));
    assert_eq!(json_number(json, "missing"), None);
    assert_eq!(json_number(r#"{"last_page":"12"}"#, "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":-1}"#, "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":99999999999999999999999999}"#, "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":"#, "last_page"), None);
    assert_eq!(json_number("", "last_page"), None);
    assert_eq!(json_number(r#"{"last_page":7"#, "last_page"), Some(7));
    // чего прежний поиск подстроки не умел: пробелы вокруг двоеточия
    assert_eq!(
        extract_paths(r#"{ "path" : "https:\/\/w.wallhaven.cc\/x.jpg" }"#),
        ["https://w.wallhaven.cc/x.jpg"]
    );
    assert_eq!(json_number(r#"{ "last_page" : 12 }"#, "last_page"), Some(12));
}
