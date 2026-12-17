// Виджет погоды: описание строк (как у стилей часов). Раскладывается и рисуется тем же кодом, что и часы.
use super::styles::{self, is_auto, Layout, Line};
use super::text::{DAYS_EN, DAYS_RU_SHORT};
use crate::config::{Config, Lang};

/// Виджет погоды: слева большой значок, справа город, температура, описание, подробности и прогноз.
pub(super) fn build_weather(cfg: &Config, w: &crate::weather::Weather, k: f32) -> Layout {
    use crate::weather::{deg, describe, icon};
    let en = cfg.lang == Lang::En;
    let px = |f: f32| ((k * f).round() as i32).max(6);
    let small = if is_auto(&cfg.font2) {
        "Bahnschrift".to_string()
    } else {
        cfg.font2.clone()
    };
    // в Michroma нет знака «°», поэтому по умолчанию — Unbounded
    let big = if is_auto(&cfg.font) || cfg.font == "Michroma" {
        "Unbounded".to_string()
    } else {
        cfg.font.clone()
    };
    let line = |text: &str, face: &str, size: i32, weight: i32, spacing_em: f32, gap: i32| -> Line {
        styles::line(text, face.to_string(), size, weight, spacing_em, gap)
    };
    let mut right = Vec::new();
    let has_city = !cfg.weather_city.is_empty();
    if has_city {
        let city = cfg.weather_city.split(',').next().unwrap_or("").trim().to_uppercase();
        right.push(line(&city, &small, px(0.016), 600, 0.3, 0));
    }
    let g = if right.is_empty() { 0 } else { px(0.02) };
    right.push(line(&deg(w.temp), &big, px(0.07), 400, 0.04, g));
    right.push(line(&describe(w.code, en).to_uppercase(), &small, px(0.02), 600, 0.12, px(0.02)));
    let mut det = Vec::new();
    if w.feels.is_finite() {
        det.push(format!("{} {}", if en { "feels" } else { "ощущается" }, deg(w.feels)));
    }
    if w.wind.is_finite() {
        det.push(format!(
            "{} {:.0} {}",
            if en { "wind" } else { "ветер" },
            w.wind,
            if en { "m/s" } else { "м/с" }
        ));
    }
    if w.humidity.is_finite() {
        det.push(format!("{:.0}%", w.humidity));
    }
    right.push(line(&det.join(" · "), &small, px(0.016), 400, 0.06, px(0.016)));
    // прогноз на следующие три дня
    let fc: Vec<String> = w
        .days
        .iter()
        .skip(1)
        .take(3)
        .map(|d| {
            let name = if en {
                DAYS_EN[d.dow][..3].to_uppercase()
            } else {
                DAYS_RU_SHORT[d.dow].to_uppercase()
            };
            format!("{} {}/{}", name, deg(d.tmax), deg(d.tmin))
        })
        .collect();
    if !fc.is_empty() {
        right.push(line(&fc.join("   "), &small, px(0.016), 400, 0.08, px(0.022)));
    }
    Layout::Split {
        // значок опускаем до уровня строки с температурой (под названием города)
        left: vec![line(
            icon(w.code, w.is_day),
            "Segoe UI Symbol",
            px(0.1),
            400,
            0.0,
            if has_city { px(0.016 * 0.72 + 0.02) } else { 0 },
        )],
        right,
        bar_w: 0,
        gap: px(0.02),
        top: true,
    }
}
