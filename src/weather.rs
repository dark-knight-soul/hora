// Погода: данные с open-meteo.com (бесплатно, без ключа). Поиск города — их же геокодер.
// Запросы идут в фоновом потоке; ответы читает общий модуль json (без сторонних библиотек).
use crate::config::Lang;
use crate::http;
use crate::i18n::tr;
use crate::json;
use crate::util::url_encode;

#[derive(Clone, Debug)]
pub struct Day {
    pub dow: usize, // день недели: 0 = воскресенье
    pub tmax: f64,
    pub tmin: f64,
}

#[derive(Clone, Debug)]
pub struct Weather {
    pub temp: f64,
    pub feels: f64,
    pub humidity: f64,
    pub wind: f64, // м/с
    pub code: i32,
    pub is_day: bool,
    pub days: Vec<Day>,      // сегодня и следующие дни
    pub fetched: (u16, u16), // во сколько обновили: (часы, минуты)
}

#[derive(Clone, Debug)]
pub struct City {
    pub name: String,
    pub region: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

impl City {
    /// «Берлин, Германия» (с областью, если она отличается от названия)
    pub fn label(&self) -> String {
        let mut parts = vec![self.name.clone()];
        if !self.region.is_empty() && self.region != self.name {
            parts.push(self.region.clone());
        }
        if !self.country.is_empty() {
            parts.push(self.country.clone());
        }
        parts.join(", ")
    }
}

// ---------------- разбор ответов ----------------
//
// Сам JSON читает общий модуль json; здесь — только то, что относится к погоде.

/// Текст по ключу для показа на экране: управляющие символы (переводы строк, табуляции — записанные
/// прямо или через `\n`, `\u0007`) выбрасываются — в названиях городов они не нужны.
fn text(obj: &str, key: &str) -> Option<String> {
    json::string(obj, key).map(|s| s.chars().filter(|c| !c.is_control()).collect())
}

/// Разбирает ответ геокодера: список найденных городов (сеть не трогает).
fn parse_cities(reply: &str) -> Vec<City> {
    let mut out = Vec::new();
    for item in json::array(reply, "results") {
        let (Some(name), Some(lat), Some(lon)) = (text(item, "name"), json::number(item, "latitude"), json::number(item, "longitude"))
        else {
            continue;
        };
        // координаты из ответа — только настоящие (в пределах Земли)
        if lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        out.push(City {
            name,
            region: text(item, "admin1").unwrap_or_default(),
            country: text(item, "country").unwrap_or_default(),
            lat,
            lon,
        });
    }
    out
}

/// Ищет города по названию (до 6 вариантов).
pub fn search(query: &str, lang: Lang) -> Result<Vec<City>, String> {
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=6&language={}&format=json",
        url_encode(query),
        // это слова самого сервиса поиска, а не config.ini (хоть сейчас они и совпадают)
        match lang {
            Lang::En => "en",
            Lang::Ru => "ru",
        }
    );
    Ok(parse_cities(&http::get_text(&url)?))
}

/// Разбирает ответ с погодой (сеть и часы не трогает). `today` — сегодняшний день недели
/// (0 = воскресенье): от него отсчитываются дни прогноза; `now` — (часы, минуты) обновления.
fn parse_forecast(reply: &str, today: usize, now: (u16, u16)) -> Result<Weather, String> {
    // только блок «current» самого ответа: одноимённые числа из других блоков — не текущая погода
    let cur = json::object(reply, "current").ok_or_else(|| tr("в ответе нет текущей погоды").to_string())?;
    let num = |key: &str| json::number(cur, key);
    let daily = json::object(reply, "daily").unwrap_or("");
    let tmax = json::numbers(daily, "temperature_2m_max");
    let tmin = json::numbers(daily, "temperature_2m_min");
    // Первый день прогноза — по дате из ответа: сервер считает дни по часовому поясу города, и там
    // уже может быть «завтра». Часы компьютера — запасной вариант, если даты в ответе нет.
    let first = first_weekday(daily).unwrap_or(today);
    // дней столько, на сколько есть и максимум, и минимум
    let days = tmax
        .iter()
        .zip(&tmin)
        .enumerate()
        .map(|(i, (&hi, &lo))| Day {
            dow: (first + i) % 7,
            tmax: hi,
            tmin: lo,
        })
        .collect();
    Ok(Weather {
        temp: num("temperature_2m").ok_or_else(|| tr("нет температуры").to_string())?,
        feels: num("apparent_temperature").unwrap_or(f64::NAN),
        humidity: num("relative_humidity_2m").unwrap_or(f64::NAN),
        wind: num("wind_speed_10m").unwrap_or(f64::NAN),
        code: num("weather_code").unwrap_or(0.0) as i32,
        is_day: num("is_day").unwrap_or(1.0) != 0.0,
        days,
        fetched: now,
    })
}

/// День недели первой даты прогноза (0 — воскресенье, как в Windows): `"time":["2026-12-16",…`.
fn first_weekday(daily: &str) -> Option<usize> {
    weekday_of(json::strings(daily, "time").first()?)
}

/// День недели (0 — воскресенье) для даты вида «2026-12-16». Счёт дней от 1 января 1970 года
/// (это был четверг) — обычная формула григорианского календаря, без таблиц и без Windows.
fn weekday_of(date: &str) -> Option<usize> {
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1600..=9999).contains(&y) {
        return None;
    }
    // год начинаем с марта: тогда високосный день — последний в году и не сдвигает месяцы
    let y = if m <= 2 { y - 1 } else { y };
    let (era, year_of_era) = (y.div_euclid(400), y.rem_euclid(400));
    let day_of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some((days + 4).rem_euclid(7) as usize)
}

/// Загружает текущую погоду и прогноз на 4 дня.
pub fn fetch(lat: f64, lon: f64) -> Result<Weather, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}\
&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day\
&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=4&wind_speed_unit=ms"
    );
    let json = http::get_text(&url)?;
    // SAFETY: SYSTEMTIME — восемь чисел u16, нули для неё — допустимое значение.
    let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: передаём указатель на свою локальную структуру; Windows заполняет её целиком
    // прямо во время вызова и указатель у себя не оставляет.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
    parse_forecast(&json, st.wDayOfWeek as usize, (st.wHour, st.wMinute))
}

// ---------------- описание погоды ----------------

/// Значок погоды (символ из шрифта Segoe UI Symbol, он есть в каждой Windows).
pub fn icon(code: i32, is_day: bool) -> &'static str {
    match code {
        0 | 1 => {
            if is_day {
                "☀"
            } else {
                "☾"
            }
        }
        2 => {
            if is_day {
                "⛅"
            } else {
                "☁"
            }
        }
        3 | 45 | 48 => "☁",
        51..=67 | 80..=82 => "☂",
        71..=77 | 85 | 86 => "❄",
        95..=99 => "⚡",
        _ => "☁",
    }
}

/// Словесное описание по коду погоды (стандарт WMO).
pub fn describe(code: i32, en: bool) -> &'static str {
    let (ru, eng) = match code {
        0 => ("Ясно", "Clear"),
        1 => ("Преимущественно ясно", "Mostly clear"),
        2 => ("Переменная облачность", "Partly cloudy"),
        3 => ("Пасмурно", "Overcast"),
        45 | 48 => ("Туман", "Fog"),
        51..=55 => ("Морось", "Drizzle"),
        56 | 57 => ("Ледяная морось", "Freezing drizzle"),
        61..=65 => ("Дождь", "Rain"),
        66 | 67 => ("Ледяной дождь", "Freezing rain"),
        71..=75 => ("Снег", "Snow"),
        77 => ("Снежная крупа", "Snow grains"),
        80..=82 => ("Ливень", "Showers"),
        85 | 86 => ("Снегопад", "Snow showers"),
        95 => ("Гроза", "Thunderstorm"),
        96 | 99 => ("Гроза с градом", "Thunderstorm, hail"),
        _ => ("—", "—"),
    };
    if en {
        eng
    } else {
        ru
    }
}

/// «12°» / «-3°» — без «+», с обычным дефисом (он есть во всех шрифтах).
pub fn deg(t: f64) -> String {
    // округляем до целого числа градусов: у целых нет «минус нуля», поэтому −0,4 даёт «0°», а не «-0°»
    format!("{}°", t.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ api.open-meteo.com на запрос из `fetch` (Ташкент, зима).
    const FORECAST: &str = concat!(
        r#"{"latitude":41.3125,"longitude":69.25,"generationtime_ms":0.0879,"utc_offset_seconds":18000,"#,
        r#""timezone":"Asia/Tashkent","timezone_abbreviation":"GMT+5","elevation":424.0,"#,
        r#""current_units":{"time":"iso8601","interval":"seconds","temperature_2m":"°C","apparent_temperature":"°C","#,
        r#""relative_humidity_2m":"%","weather_code":"wmo code","wind_speed_10m":"m/s","is_day":""},"#,
        r#""current":{"time":"2026-12-16T14:30","interval":900,"temperature_2m":3.4,"apparent_temperature":0.1,"#,
        r#""relative_humidity_2m":71,"weather_code":3,"wind_speed_10m":2.31,"is_day":1},"#,
        r#""daily_units":{"time":"iso8601","weather_code":"wmo code","temperature_2m_max":"°C","temperature_2m_min":"°C"},"#,
        r#""daily":{"time":["2026-12-16","2026-12-17","2026-12-18","2026-12-19"],"weather_code":[3,61,71,0],"#,
        r#""temperature_2m_max":[4.1,2.0,-0.5,1.3],"temperature_2m_min":[-1.2,-3.0,-6.4,-5.0]}}"#,
    );

    /// Ответ geocoding-api.open-meteo.com: три города, у третьего нет области (admin1).
    const CITIES: &str = concat!(
        r#"{"results":[{"id":1512569,"name":"Ташкент","latitude":41.26465,"longitude":69.21627,"elevation":424.0,"#,
        r#""feature_code":"PPLC","country_code":"UZ","admin1_id":1484839,"timezone":"Asia/Tashkent","population":1978028,"#,
        r#""country_id":1512440,"country":"Узбекистан","admin1":"Ташкент"},"#,
        r#"{"id":5128581,"name":"New York","latitude":40.71427,"longitude":-74.00597,"elevation":10.0,"feature_code":"PPL","#,
        r#""country_code":"US","admin1_id":5128638,"timezone":"America/New_York","population":8804190,"#,
        r#""country_id":6252001,"country":"United States","admin1":"New York"},"#,
        r#"{"id":1880252,"name":"Singapore","latitude":1.28967,"longitude":103.85007,"elevation":28.0,"feature_code":"PPLC","#,
        r#""country_code":"SG","timezone":"Asia/Singapore","population":3547809,"country_id":1880251,"country":"Singapore"}],"#,
        r#""generationtime_ms":0.6199}"#,
    );

    /// Сообщение на одном из двух языков: язык тестов зависит от Windows, а его могут
    /// переключать другие тесты, поэтому принимаем и русский текст, и его перевод.
    fn says(err: &str, ru: &str, en: &str) -> bool {
        err == ru || err == en
    }

    fn no_current(r: Result<Weather, String>) -> bool {
        says(&r.unwrap_err(), "в ответе нет текущей погоды", "the reply has no current weather")
    }

    fn no_temp(r: Result<Weather, String>) -> bool {
        says(&r.unwrap_err(), "нет температуры", "no temperature in the reply")
    }

    /// Город с одним полем названия — для проверки разбора строк.
    fn city_named(raw_name: &str) -> Option<String> {
        let json = format!(r#"{{"results":[{{"id":1,"name":"{raw_name}","latitude":1.5,"longitude":2.5,"country":"X"}}]}}"#);
        parse_cities(&json).first().map(|c| c.name.clone())
    }

    // ----- прогноз -----

    #[test]
    fn forecast_usual_reply() {
        let w = parse_forecast(FORECAST, 3, (14, 30)).unwrap();
        assert_eq!(w.temp, 3.4);
        assert_eq!(w.feels, 0.1);
        assert_eq!(w.humidity, 71.0);
        assert_eq!(w.wind, 2.31);
        assert_eq!(w.code, 3);
        assert!(w.is_day);
        assert_eq!(w.fetched, (14, 30));
        let days: Vec<(usize, f64, f64)> = w.days.iter().map(|d| (d.dow, d.tmax, d.tmin)).collect();
        assert_eq!(days, [(3, 4.1, -1.2), (4, 2.0, -3.0), (5, -0.5, -6.4), (6, 1.3, -5.0)]);
    }

    #[test]
    fn forecast_weekdays_come_from_the_reply_dates() {
        // На компьютере пятница (5), а в городе по ответу сервера — среда, 16 декабря 2026:
        // верим датам ответа, иначе подписи дней у далёкого города съезжают на один.
        let w = parse_forecast(FORECAST, 5, (0, 0)).unwrap();
        let dows: Vec<usize> = w.days.iter().map(|d| d.dow).collect();
        assert_eq!(dows, [3, 4, 5, 6]);
    }

    #[test]
    fn forecast_weekdays_wrap_after_saturday() {
        // пятница, 18 декабря 2026: после субботы идёт воскресенье (0)
        let json = FORECAST.replace(
            r#""time":["2026-12-16","2026-12-17","2026-12-18","2026-12-19"]"#,
            r#""time":["2026-12-18","2026-12-19","2026-12-20","2026-12-21"]"#,
        );
        let w = parse_forecast(&json, 1, (0, 0)).unwrap();
        let dows: Vec<usize> = w.days.iter().map(|d| d.dow).collect();
        assert_eq!(dows, [5, 6, 0, 1]);
    }

    #[test]
    fn forecast_weekdays_fall_back_to_the_pc_clock() {
        // дат в ответе нет или они не читаются — считаем от дня недели компьютера
        for dates in [r#""time":[]"#, r#""time":["вчера","завтра"]"#, r#""time":["2026-13-40"]"#] {
            let json = FORECAST.replace(r#""time":["2026-12-16","2026-12-17","2026-12-18","2026-12-19"]"#, dates);
            let w = parse_forecast(&json, 5, (0, 0)).unwrap();
            let dows: Vec<usize> = w.days.iter().map(|d| d.dow).collect();
            assert_eq!(dows, [5, 6, 0, 1], "{dates}");
        }
    }

    #[test]
    fn weekday_of_known_dates() {
        assert_eq!(weekday_of("1970-01-01"), Some(4), "четверг");
        assert_eq!(weekday_of("2000-02-29"), Some(2), "вторник, високосный день");
        assert_eq!(weekday_of("2024-02-29"), Some(4));
        assert_eq!(weekday_of("2026-12-17"), Some(4));
        assert_eq!(weekday_of("2026-12-20"), Some(0), "воскресенье");
        assert_eq!(weekday_of("2027-01-01"), Some(5));
        assert_eq!(weekday_of("1969-12-31"), Some(3), "до 1970 года — без ухода в минус");
        for bad in [
            "",
            "2026",
            "2026-12",
            "2026-00-10",
            "2026-12-32",
            "2026-12-17-01",
            "12/17/2026",
            "0-1-1",
        ] {
            assert_eq!(weekday_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn forecast_without_daily() {
        let json = concat!(
            r#"{"latitude":41.3125,"longitude":69.25,"current_units":{"temperature_2m":"°C"},"#,
            r#""current":{"time":"2026-12-16T14:30","interval":900,"temperature_2m":3.4,"apparent_temperature":0.1,"#,
            r#""relative_humidity_2m":71,"weather_code":61,"wind_speed_10m":2.31,"is_day":0}}"#,
        );
        let w = parse_forecast(json, 3, (9, 5)).unwrap();
        assert_eq!((w.temp, w.code, w.is_day), (3.4, 61, false));
        assert!(w.days.is_empty());
    }

    #[test]
    fn forecast_without_current() {
        let json = concat!(
            r#"{"latitude":41.3125,"longitude":69.25,"current_units":{"temperature_2m":"°C"},"#,
            r#""daily":{"time":["2026-12-16"],"temperature_2m_max":[4.1],"temperature_2m_min":[-1.2]}}"#,
        );
        // блок «current_units» с единицами измерения — это не текущая погода
        assert!(no_current(parse_forecast(json, 3, (9, 5))));
    }

    #[test]
    fn forecast_negative_and_fractional() {
        let json = concat!(
            r#"{"current":{"time":"2026-01-10T03:00","interval":900,"temperature_2m":-12.75,"apparent_temperature":-19.3,"#,
            r#""relative_humidity_2m":88,"weather_code":71,"wind_speed_10m":0.05,"is_day":0},"#,
            r#""daily":{"temperature_2m_max":[-8.5,-0.0,0.4],"temperature_2m_min":[-21.25,-15,-0.6]}}"#,
        );
        let w = parse_forecast(json, 6, (3, 0)).unwrap();
        assert_eq!((w.temp, w.feels, w.humidity, w.wind), (-12.75, -19.3, 88.0, 0.05));
        assert!(!w.is_day);
        let days: Vec<(usize, f64, f64)> = w.days.iter().map(|d| (d.dow, d.tmax, d.tmin)).collect();
        assert_eq!(days, [(6, -8.5, -21.25), (0, 0.0, -15.0), (1, 0.4, -0.6)]);
    }

    #[test]
    fn forecast_exponent() {
        let json = concat!(
            r#"{"current":{"temperature_2m":1.5e1,"apparent_temperature":-2E0,"relative_humidity_2m":5e+1,"#,
            r#""weather_code":0,"wind_speed_10m":2.5E-1,"is_day":1},"#,
            r#""daily":{"temperature_2m_max":[1e1,2.5e0],"temperature_2m_min":[-1e1,-5E-1]}}"#,
        );
        let w = parse_forecast(json, 0, (0, 0)).unwrap();
        assert_eq!((w.temp, w.feels, w.humidity, w.wind), (15.0, -2.0, 50.0, 0.25));
        let days: Vec<(f64, f64)> = w.days.iter().map(|d| (d.tmax, d.tmin)).collect();
        assert_eq!(days, [(10.0, -10.0), (2.5, -0.5)]);
    }

    #[test]
    fn forecast_only_temperature() {
        let w = parse_forecast(r#"{"current":{"temperature_2m":-5}}"#, 2, (7, 0)).unwrap();
        assert_eq!(w.temp, -5.0);
        // чего нет в ответе — «не число»: виджет такие строки просто не показывает
        assert!(w.feels.is_nan() && w.humidity.is_nan() && w.wind.is_nan());
        assert_eq!(w.code, 0);
        assert!(w.is_day);
        assert!(w.days.is_empty());
    }

    #[test]
    fn forecast_tolerates_space_after_colon() {
        let w = parse_forecast(r#"{"current":{"temperature_2m": 7.5, "weather_code": 2}}"#, 0, (0, 0)).unwrap();
        assert_eq!((w.temp, w.code), (7.5, 2));
    }

    #[test]
    fn forecast_garbage() {
        let api_error = r#"{"error":true,"reason":"Latitude must be in range of -90 to 90°. Given: 141.3."}"#;
        for json in ["", "{", "null", "<html><body>502 Bad Gateway</body></html>", api_error] {
            assert!(no_current(parse_forecast(json, 0, (0, 0))), "{json}");
        }
        for json in [
            r#"{"current":{}}"#,
            r#"{"current":{"#,
            r#"{"current":{"time":"2026-12-16T14:30","weather_code":3}}"#,
            r#"{"current":{"temperature_2m":null,"weather_code":3}}"#,
            r#"{"current":{"temperature_2m":"тепло"}}"#,
            r#"{"current":{"temperature_2m":-}}"#,
            r#"{"current":{"temperature_2m":1.2.3}}"#,
            // слишком большое число превращается в бесконечность — это не температура
            r#"{"current":{"temperature_2m":1e999}}"#,
            // температура лежит уже за пределами блока current
            r#"{"current":{"weather_code":3},"temperature_2m":5}"#,
        ] {
            assert!(no_temp(parse_forecast(json, 0, (0, 0))), "{json}");
        }
    }

    #[test]
    fn forecast_null_does_not_shift_days() {
        let json = concat!(
            r#"{"current":{"temperature_2m":1},"#,
            r#""daily":{"temperature_2m_max":[4.1,null,-0.5,1.3],"temperature_2m_min":[-1.2,-3.0,-6.4,-5.0]}}"#,
        );
        let w = parse_forecast(json, 1, (0, 0)).unwrap();
        // прогноз обрывается на пропуске: лучше меньше дней, чем послезавтрашняя погода под видом завтрашней
        let days: Vec<(usize, f64, f64)> = w.days.iter().map(|d| (d.dow, d.tmax, d.tmin)).collect();
        assert_eq!(days, [(1, 4.1, -1.2)]);
    }

    #[test]
    fn forecast_uneven_and_empty_arrays() {
        let json = r#"{"current":{"temperature_2m":1},"daily":{"temperature_2m_max":[4.1,2.0,-0.5],"temperature_2m_min":[-1.2,-3.0]}}"#;
        assert_eq!(parse_forecast(json, 0, (0, 0)).unwrap().days.len(), 2);
        let json = r#"{"current":{"temperature_2m":1},"daily":{"temperature_2m_max":[],"temperature_2m_min":[]}}"#;
        assert!(parse_forecast(json, 0, (0, 0)).unwrap().days.is_empty());
        // массив оборван на середине (ответ пришёл не целиком)
        let json = r#"{"current":{"temperature_2m":1},"daily":{"temperature_2m_max":[4.1,2.0],"temperature_2m_min":[-1.2,-3"#;
        assert_eq!(parse_forecast(json, 0, (0, 0)).unwrap().days.len(), 2);
    }

    // ----- города -----

    #[test]
    fn cities_several_results() {
        let c = parse_cities(CITIES);
        assert_eq!(c.len(), 3);
        assert_eq!(
            (c[0].name.as_str(), c[0].region.as_str(), c[0].country.as_str()),
            ("Ташкент", "Ташкент", "Узбекистан")
        );
        assert_eq!((c[0].lat, c[0].lon), (41.26465, 69.21627));
        assert_eq!((c[1].name.as_str(), c[1].country.as_str()), ("New York", "United States"));
        assert_eq!((c[1].lat, c[1].lon), (40.71427, -74.00597));
        assert_eq!(c[0].label(), "Ташкент, Узбекистан");
        assert_eq!(c[1].label(), "New York, United States");
    }

    #[test]
    fn cities_without_admin1() {
        let c = parse_cities(CITIES);
        // область не «занимается» у соседа и не путается с числовым полем admin1_id
        assert_eq!(c[2].region, "");
        assert_eq!(c[2].country, "Singapore");
        assert_eq!(c[2].label(), "Singapore, Singapore");
    }

    #[test]
    fn cities_nothing_found_or_garbage() {
        assert!(parse_cities(r#"{"generationtime_ms":0.5}"#).is_empty());
        assert!(parse_cities(r#"{"results":[],"generationtime_ms":0.5}"#).is_empty());
        assert!(parse_cities("").is_empty());
        assert!(parse_cities("<html>502</html>").is_empty());
        assert!(parse_cities(r#"{"error":true,"reason":"Parameter count must be between 1 and 100."}"#).is_empty());
        // запись без названия или без координат пропускается, остальные остаются
        let json = concat!(
            r#"{"results":[{"id":1,"latitude":1.0,"longitude":2.0},{"id":2,"name":"A","longitude":2.0},"#,
            r#"{"id":3,"name":"B","latitude":null,"longitude":2.0},{"id":4,"name":"Good","latitude":1.0,"longitude":2.0}]}"#,
        );
        let c = parse_cities(json);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "Good");
    }

    #[test]
    fn cities_outside_earth_are_dropped() {
        let json = concat!(
            r#"{"results":[{"id":1,"name":"North","latitude":90.5,"longitude":10.0},"#,
            r#"{"id":2,"name":"South","latitude":-91,"longitude":10.0},"#,
            r#"{"id":3,"name":"East","latitude":10.0,"longitude":180.01},"#,
            r#"{"id":4,"name":"West","latitude":10.0,"longitude":-200},"#,
            r#"{"id":5,"name":"Huge","latitude":1e999,"longitude":10.0},"#,
            r#"{"id":6,"name":"Pole","latitude":-90,"longitude":180},"#,
            r#"{"id":7,"name":"Zero","latitude":0,"longitude":-180.0}]}"#,
        );
        let names: Vec<String> = parse_cities(json).into_iter().map(|c| c.name).collect();
        // ровно на границе — ещё Земля
        assert_eq!(names, ["Pole", "Zero"]);
    }

    #[test]
    fn cities_escaped_quote_and_slashes() {
        assert_eq!(city_named(r#"Кафе \"Плов\""#).as_deref(), Some(r#"Кафе "Плов""#));
        assert_eq!(city_named(r#"A\\B\/C"#).as_deref(), Some(r#"A\B/C"#));
        // кавычка внутри названия не обрывает его, а следующее поле читается как обычно
        let json = r#"{"results":[{"id":1,"name":"\"Q\"","latitude":1,"longitude":2,"country":"Страна \"X\"","admin1":"R"}]}"#;
        let c = parse_cities(json);
        assert_eq!(
            (c[0].name.as_str(), c[0].country.as_str(), c[0].region.as_str()),
            (r#""Q""#, r#"Страна "X""#, "R")
        );
    }

    #[test]
    fn cities_unicode_escapes() {
        assert_eq!(city_named(r"Ташкент").as_deref(), Some("Ташкент"));
        assert_eq!(city_named(r"Zürich").as_deref(), Some("Zürich"));
        // неполный или испорченный код пропадает, не ломая остальное
        assert_eq!(city_named(r"A\u00zzB").as_deref(), Some("AB"));
        assert_eq!(city_named(r"A\u+041B").as_deref(), Some("AB"));
    }

    #[test]
    fn cities_surrogate_pairs_become_one_char() {
        assert_eq!(city_named(r"Rain 🌧 City").as_deref(), Some("Rain \u{1F327} City"));
        assert_eq!(city_named(r"😀").as_deref(), Some("\u{1F600}"));
        // самый первый и самый последний символ, которые записываются парой
        assert_eq!(city_named(r"𐀀􏿿").as_deref(), Some("\u{10000}\u{10FFFF}"));
        // половинка без пары пропадает, соседние символы остаются
        assert_eq!(city_named(r"A\uD83CB").as_deref(), Some("AB"));
        assert_eq!(city_named(r"A\uDF27B").as_deref(), Some("AB"));
        assert_eq!(city_named(r"A\uD83CBC").as_deref(), Some("ABC"));
        assert_eq!(city_named(r"A\uD83C🌧").as_deref(), Some("A\u{1F327}"));
        assert_eq!(city_named(r"A\uD83C").as_deref(), Some("A"));
    }

    #[test]
    fn cities_control_chars_are_removed() {
        assert_eq!(city_named(r"Line\nBreak\tTab\r\b\f").as_deref(), Some("LineBreakTab"));
        assert_eq!(city_named(r"Bell\u0007\u0000\u001b\u009fEnd").as_deref(), Some("BellEnd"));
        // «сырой» управляющий символ прямо в тексте ответа
        assert_eq!(city_named("Raw\u{7}\nName").as_deref(), Some("RawName"));
    }

    #[test]
    fn cities_unclosed_string_is_skipped() {
        assert!(parse_cities(r#"{"results":[{"id":1,"name":"Tashk"#).is_empty());
        assert!(parse_cities(r#"{"results":[{"id":1,"name":"Tashkent\"#).is_empty());
    }

    // ----- описание погоды -----

    #[test]
    fn icons() {
        assert_eq!((icon(0, true), icon(0, false)), ("☀", "☾"));
        assert_eq!((icon(1, true), icon(1, false)), ("☀", "☾"));
        assert_eq!((icon(2, true), icon(2, false)), ("⛅", "☁"));
        for code in [3, 45, 48] {
            assert_eq!((icon(code, true), icon(code, false)), ("☁", "☁"), "{code}");
        }
        for code in [51, 55, 57, 61, 65, 67, 80, 82] {
            assert_eq!(icon(code, true), "☂", "{code}");
        }
        for code in [71, 75, 77, 85, 86] {
            assert_eq!(icon(code, false), "❄", "{code}");
        }
        for code in [95, 96, 99] {
            assert_eq!(icon(code, true), "⚡", "{code}");
        }
        // неизвестный код — нейтральное облако
        for code in [-1, 4, 100, i32::MAX] {
            assert_eq!(icon(code, true), "☁", "{code}");
        }
    }

    #[test]
    fn describe_ru_and_en() {
        assert_eq!((describe(0, false), describe(0, true)), ("Ясно", "Clear"));
        assert_eq!((describe(3, false), describe(3, true)), ("Пасмурно", "Overcast"));
        assert_eq!((describe(48, false), describe(48, true)), ("Туман", "Fog"));
        assert_eq!((describe(63, false), describe(63, true)), ("Дождь", "Rain"));
        assert_eq!((describe(67, false), describe(67, true)), ("Ледяной дождь", "Freezing rain"));
        assert_eq!((describe(73, false), describe(73, true)), ("Снег", "Snow"));
        assert_eq!((describe(81, false), describe(81, true)), ("Ливень", "Showers"));
        assert_eq!((describe(95, false), describe(95, true)), ("Гроза", "Thunderstorm"));
        assert_eq!((describe(99, false), describe(99, true)), ("Гроза с градом", "Thunderstorm, hail"));
    }

    #[test]
    fn describe_every_wmo_code_has_both_texts() {
        // все коды, которые отдаёт open-meteo
        for code in [
            0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82, 85, 86, 95, 96, 99,
        ] {
            let (ru, en) = (describe(code, false), describe(code, true));
            assert!(ru != "—" && en != "—", "{code}");
            assert!(ru.chars().any(|c| ('а'..='я').contains(&c)), "{code}: русский текст — {ru}");
            assert!(en.is_ascii(), "{code}: английский текст — {en}");
        }
    }

    #[test]
    fn describe_unknown_code() {
        for code in [-1, 4, 50, 97, 100, i32::MIN] {
            assert_eq!((describe(code, false), describe(code, true)), ("—", "—"), "{code}");
        }
    }

    #[test]
    fn degrees() {
        assert_eq!(deg(12.4), "12°");
        assert_eq!(deg(12.5), "13°");
        assert_eq!(deg(-3.2), "-3°");
        assert_eq!(deg(-0.5), "-1°");
        assert_eq!(deg(0.0), "0°");
        assert_eq!(deg(0.4), "0°");
        // чуть ниже нуля — всё равно «0°», без минуса
        assert_eq!(deg(-0.4), "0°");
        assert_eq!(deg(-0.0), "0°");
        assert_eq!(deg(-40.0), "-40°");
    }

    #[test]
    fn city_label() {
        let city = |name: &str, region: &str, country: &str| City {
            name: name.into(),
            region: region.into(),
            country: country.into(),
            lat: 0.0,
            lon: 0.0,
        };
        assert_eq!(
            city("Самарканд", "Самаркандская область", "Узбекистан").label(),
            "Самарканд, Самаркандская область, Узбекистан"
        );
        // область с тем же названием, что и город, не повторяется
        assert_eq!(city("Berlin", "Berlin", "Germany").label(), "Berlin, Germany");
        assert_eq!(city("Berlin", "", "Germany").label(), "Berlin, Germany");
        assert_eq!(city("Berlin", "Brandenburg", "").label(), "Berlin, Brandenburg");
        assert_eq!(city("Berlin", "", "").label(), "Berlin");
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("Tashkent"), "Tashkent");
        assert_eq!(url_encode("Az-09_.~"), "Az-09_.~");
        assert_eq!(url_encode("New York"), "New%20York");
        // пробелы по краям отбрасываются: человек мог случайно их набрать
        assert_eq!(url_encode("  Rio de Janeiro \t"), "Rio%20de%20Janeiro");
        assert_eq!(url_encode("Ташкент"), "%D0%A2%D0%B0%D1%88%D0%BA%D0%B5%D0%BD%D1%82");
        // знаки, которые сломали бы строку запроса
        assert_eq!(url_encode("a&b=c/d?e#f+g%h"), "a%26b%3Dc%2Fd%3Fe%23f%2Bg%25h");
        assert_eq!(url_encode("São Paulo"), "S%C3%A3o%20Paulo");
        assert_eq!(url_encode(""), "");
        assert_eq!(url_encode("   "), "");
    }
}
