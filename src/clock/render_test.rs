// Режим проверки дизайна без окон: Hora.exe --render-test <файл.bmp> … — часы или погода на сером фоне.
use super::compose::{compose, compose_weather};
use super::fonts::FontStore;
use super::time::{local_time, parse_render_time};
use crate::config::Config;

/// Для проверки дизайна: рисует часы (или погоду) поверх серого градиента и сохраняет в BMP.
pub fn render_test(cfg: &Config, out: &std::path::Path, area: (i32, i32), weather: Option<&crate::weather::Weather>) -> bool {
    let mut fonts = FontStore::default();
    // HORA_RENDER_TIME=2026-03-07T09:41:05 — нарисовать заданное время вместо текущего:
    // так картинки проверки получаются одинаковыми от запуска к запуску и их можно сравнивать побайтно
    let st = std::env::var("HORA_RENDER_TIME")
        .ok()
        .and_then(|v| parse_render_time(&v))
        .unwrap_or_else(local_time);
    let fr = match weather {
        Some(w) => compose_weather(cfg, &st, area, &mut fonts, w),
        None => compose(cfg, &st, area, &mut fonts),
    };
    let Some(fr) = fr else { return false };
    let pad = area.1 / 20;
    let w = (fr.all.right - fr.all.left) + pad * 2;
    let h = (fr.all.bottom - fr.all.top) + pad * 2;
    let src = fr.pixels();
    let mut data = Vec::with_capacity((w * h * 3) as usize);
    let row_pad = (4 - (w * 3) % 4) % 4;
    // HORA_RENDER_FLAT=<0..255> — ровный серый фон вместо перехода (для картинок в README)
    let flat: Option<u32> = std::env::var("HORA_RENDER_FLAT")
        .ok()
        .and_then(|v| v.parse().ok())
        .map(|v: u32| v.min(255));
    for yy in (0..h).rev() {
        for xx in 0..w {
            // фон: от светло-серого к тёмному, как на примере
            let bg = if let Some(v) = flat {
                v
            } else if cfg.halo {
                // пёстрый фон для проверки ореола: крупная чёрно-белая шахматка
                if (xx / 90 + yy / 70) % 2 == 0 {
                    12
                } else {
                    238
                }
            } else {
                (190.0 - 150.0 * (xx as f32 / w as f32 * 0.6 + yy as f32 / h as f32 * 0.4)) as u32
            };
            let sx = xx - pad + fr.all.left;
            let sy = yy - pad + fr.all.top;
            let (mut r, mut g, mut b) = (bg, bg, bg);
            if sx >= 0 && sy >= 0 && sx < fr.w && sy < fr.h {
                let p = src[(sy * fr.w + sx) as usize];
                let a = p >> 24;
                let op = cfg.opacity;
                let a2 = a * op / 100;
                let pr = ((p >> 16) & 0xFF) * op / 100;
                let pg = ((p >> 8) & 0xFF) * op / 100;
                let pb = (p & 0xFF) * op / 100;
                r = pr + bg * (255 - a2) / 255;
                g = pg + bg * (255 - a2) / 255;
                b = pb + bg * (255 - a2) / 255;
            }
            data.push(b.min(255) as u8);
            data.push(g.min(255) as u8);
            data.push(r.min(255) as u8);
        }
        data.extend(std::iter::repeat_n(0u8, row_pad as usize));
    }
    write_bmp(out, w, h, &data)
}

/// Сохраняет картинку в BMP (24 бита на точку). `data` — строки снизу вверх, B-G-R, каждая дополнена до 4 байт.
fn write_bmp(out: &std::path::Path, w: i32, h: i32, data: &[u8]) -> bool {
    let mut f = Vec::new();
    let file_size = 54 + data.len() as u32;
    f.extend_from_slice(b"BM");
    f.extend_from_slice(&file_size.to_le_bytes());
    f.extend_from_slice(&0u32.to_le_bytes());
    f.extend_from_slice(&54u32.to_le_bytes());
    f.extend_from_slice(&40u32.to_le_bytes());
    f.extend_from_slice(&w.to_le_bytes());
    f.extend_from_slice(&h.to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&24u16.to_le_bytes());
    f.extend_from_slice(&[0u8; 24]);
    f.extend_from_slice(data);
    std::fs::write(out, f).is_ok()
}
