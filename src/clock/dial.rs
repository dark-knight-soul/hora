// Стрелочный циферблат: деления, стрелки и кольцо — прямо в маску прозрачности, со своим сглаживанием.
use super::SysTime;

/// Расстояние от точки (px, py) до отрезка (ax, ay)–(bx, by).
fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (ax + dx * t, ay + dy * t);
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

/// Рисует стрелочный циферблат со сглаживанием (GDI рисует линии без сглаживания, поэтому считаем сами).
pub(super) fn draw_dial(a: &mut [u8], cw: i32, cx: f32, cy: f32, r: f32, st: &SysTime, seconds: bool) {
    // отрезки: (x1, y1, x2, y2, полутолщина)
    let mut ticks: Vec<(f32, f32, f32, f32, f32)> = Vec::new();
    for i in 0..60 {
        let five = i % 5 == 0;
        let major = i % 15 == 0;
        let (r0, hw) = if major {
            (0.74, 0.026)
        } else if five {
            (0.8, 0.014)
        } else {
            (0.9, 0.005)
        };
        let (s, c) = (i as f32 * 6.0).to_radians().sin_cos();
        ticks.push((
            cx + s * r * r0,
            cy - c * r * r0,
            cx + s * r * 0.95,
            cy - c * r * 0.95,
            (r * hw).max(0.6),
        ));
    }
    let hand = |deg: f32, len: f32, tail: f32, hw: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        (
            cx - s * r * tail,
            cy + c * r * tail,
            cx + s * r * len,
            cy - c * r * len,
            (r * hw).max(0.8),
        )
    };
    let sec = st.wSecond as f32;
    let min = st.wMinute as f32 + if seconds { sec / 60.0 } else { 0.0 };
    let hour = (st.wHour % 12) as f32 + min / 60.0;
    let mut hands = vec![hand(hour * 30.0, 0.5, 0.06, 0.032), hand(min * 6.0, 0.78, 0.06, 0.02)];
    if seconds {
        hands.push(hand(sec * 6.0, 0.86, 0.16, 0.007));
    }
    let ri = r.ceil() as i32 + 2;
    let ch = a.len() as i32 / cw;
    for y in (cy as i32 - ri).max(0)..(cy as i32 + ri).min(ch) {
        for x in (cx as i32 - ri).max(0)..(cx as i32 + ri).min(cw) {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dc = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            // сглаживание: покрытие = 0.5 − расстояние до края фигуры (в пикселях)
            let mut cov = (0.5 - ((dc - r * 0.99).abs() - (r * 0.006).max(0.6))).clamp(0.0, 1.0); // тонкое кольцо
            cov = cov.max((0.5 - (dc - r * 0.045)).clamp(0.0, 1.0)); // центр
            if dc > r * 0.7 && dc < r {
                for t in &ticks {
                    cov = cov.max((0.5 - (seg_dist(fx, fy, t.0, t.1, t.2, t.3) - t.4)).clamp(0.0, 1.0));
                }
            }
            for t in &hands {
                cov = cov.max((0.5 - (seg_dist(fx, fy, t.0, t.1, t.2, t.3) - t.4)).clamp(0.0, 1.0));
            }
            let i = (y * cw + x) as usize;
            a[i] = a[i].max((cov * 255.0) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::raster::bbox;
    use super::super::time::at;
    use super::*;

    #[test]
    fn distance_to_segment() {
        // точка над серединой отрезка — расстояние по перпендикуляру
        assert_eq!(seg_dist(5.0, 3.0, 0.0, 0.0, 10.0, 0.0), 3.0);
        assert_eq!(seg_dist(5.0, 0.0, 0.0, 0.0, 10.0, 0.0), 0.0);
        // за концом отрезка — расстояние до конца
        assert_eq!(seg_dist(13.0, 4.0, 0.0, 0.0, 10.0, 0.0), 5.0);
        assert_eq!(seg_dist(-3.0, -4.0, 0.0, 0.0, 10.0, 0.0), 5.0);
        // отрезок-точка
        assert_eq!(seg_dist(3.0, 4.0, 0.0, 0.0, 0.0, 0.0), 5.0);
    }

    fn dial(time: &str, seconds: bool) -> Vec<u8> {
        let mut a = vec![0u8; 80 * 80];
        draw_dial(&mut a, 80, 40.0, 40.0, 36.0, &at(time), seconds);
        a
    }

    #[test]
    fn dial_fits_its_circle() {
        let a = dial("2026-03-07T16:29:31", true);
        let r = bbox(&a, 80, 80).unwrap();
        // кольцо радиусом 36 вокруг центра (40, 40): рамка 4..76 с точностью до сглаживания
        assert!((3..=5).contains(&r.left) && (3..=5).contains(&r.top) && (75..=77).contains(&r.right) && (75..=77).contains(&r.bottom));
        // центр закрашен, углы картинки — нет
        assert_eq!(a[40 * 80 + 40], 255);
        assert_eq!((a[0], a[79], a[79 * 80], a[79 * 80 + 79]), (0, 0, 0, 0));
    }

    #[test]
    fn hands_point_at_time() {
        // 3:00 — часовая стрелка вправо, минутная вверх
        let a = dial("2026-03-07T03:00:00", false);
        let at_px = |x: usize, y: usize| a[y * 80 + x];
        assert_eq!(at_px(40 + 12, 40), 255, "часовая — вправо");
        assert_eq!(at_px(40 - 12, 40), 0, "слева стрелок нет");
        // минутная тоньше и лежит ровно между двумя столбцами точек — закрашена не до конца
        assert!(at_px(40, 40 - 22) > 150, "минутная — вверх");
        assert_eq!(at_px(40, 40 + 22), 0, "внизу стрелок нет");
        // 15:00 показывается так же, как 3:00
        assert_eq!(a, dial("2026-03-07T15:00:00", false));
        // 6:30 без секунд: минутная вниз, часовая — между 6 и 7
        let b = dial("2026-03-07T06:30:00", false);
        assert!(b[(40 + 22) * 80 + 40] > 150);
        assert_eq!(b[(40 - 22) * 80 + 40], 0);
    }

    #[test]
    fn second_hand_only_when_asked() {
        // 12:00:15 — секундная стрелка вправо (длинная и тонкая), без секунд её нет
        let with = dial("2026-03-07T12:00:15", true);
        let without = dial("2026-03-07T12:00:15", false);
        let x = 40 + 20; // ближе делений на ободе — здесь может быть только стрелка
        assert!(with[40 * 80 + x] > 150);
        assert_eq!(without[40 * 80 + x], 0);
        // без секунд минутная стрелка стоит ровно на делении и секунды картинку не меняют
        assert_eq!(without, dial("2026-03-07T12:00:45", false));
    }

    // в полдень обе стрелки смотрят вверх — картинка зеркальна слева направо (с точностью до сглаживания)
    #[test]
    fn noon_is_symmetric() {
        let a = dial("2026-03-07T12:00:00", false);
        for y in 0..80 {
            for x in 0..40 {
                let (l, r) = (a[y * 80 + x] as i32, a[y * 80 + 79 - x] as i32);
                assert!((l - r).abs() <= 3, "точка ({x}, {y}): {l} и {r}");
            }
        }
    }

    #[test]
    fn dial_keeps_what_is_drawn_and_clips() {
        // уже нарисованное не затирается: прозрачность только растёт
        let mut a = vec![200u8; 80 * 80];
        draw_dial(&mut a, 80, 40.0, 40.0, 36.0, &at("2026-03-07T10:10:00"), false);
        assert!(a.iter().all(|&v| v >= 200));
        // циферблат, наполовину вылезший за картинку, рисуется без падения
        let mut b = vec![0u8; 40 * 30];
        draw_dial(&mut b, 40, 2.0, 1.0, 36.0, &at("2026-03-07T10:10:00"), true);
        draw_dial(&mut b, 40, 60.0, 50.0, 36.0, &at("2026-03-07T10:10:00"), true);
        assert!(b.iter().any(|&v| v > 0));
    }
}
