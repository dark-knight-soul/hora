// Clock — перерисовка: какие мониторы нужны, картинки часов и погоды для каждого, цвет «авто» и подложка.
use super::anim::anim_windows;
use super::compose::{compose, compose_weather, Frame};
use super::desktop::{right_below, Host};
use super::fonts::FontStore;
use super::monitors::{clock_targets, monitors, weather_targets, Mon};
use super::paint::PAINT;
use super::place::{place, place_at};
use super::plate::{make_layer, BlurCache, Plate};
use super::raster::luma;
use super::time::local_time;
use super::window::Clock;
use super::SysTime;
use crate::config::{Backdrop, Config, COLOR_AUTO};
use crate::util::log;
use crate::weather::Weather;
use windows_sys::Win32::Foundation::{GetLastError, HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Что нарисовать в одном окне: настройки, время, монитор, показывать ли часы и погоду.
struct Job<'a> {
    cfg: &'a Config,
    st: &'a SysTime,
    m: Mon,
    show_clock: bool,
    weather: Option<&'a Weather>,
}

/// Цвет «авто» без подложки: каким сделать текст, глядя на обои под ним (`light`, `dark` — доли светлых
/// и тёмных точек). None — оставить как есть (белый с обычной тенью).
fn auto_recolor(cfg: &Config, light: f32, dark: f32) -> Option<Config> {
    if light > 0.7 {
        // почти всё под текстом светлое — тёмный текст
        let mut c = cfg.clone();
        c.color = 0x1C1E22;
        Some(c)
    } else if light > 0.15 && dark > 0.15 {
        // пёстрый фон (и светлое, и тёмное) — белый текст с плотным тёмным ореолом, как у субтитров
        let mut c = cfg.clone();
        c.halo = true;
        c.shadow = true;
        Some(c)
    } else {
        None
    }
}

impl Clock {
    /// Перерисовывает часы и виджет погоды на всех выбранных мониторах.
    pub fn render(&mut self, cfg: &Config, weather: Option<&crate::weather::Weather>) {
        let mons = monitors();
        let clock_on: Vec<usize> = if cfg.clock { clock_targets(cfg, &mons) } else { Vec::new() };
        let weather_on: Vec<usize> = if cfg.weather && weather.is_some() {
            weather_targets(cfg, &mons)
        } else {
            Vec::new()
        };
        let mut idx: Vec<usize> = clock_on.iter().chain(weather_on.iter()).copied().collect();
        idx.sort_unstable();
        idx.dedup();
        if self.all_monitors {
            idx = (0..mons.len()).collect();
        }
        if idx.is_empty() {
            self.hide();
            return;
        }
        let want: Vec<(usize, RECT)> = idx.iter().map(|&i| (i, mons[i].rect)).collect();
        self.ensure(&want);
        let st = local_time();
        // «наши» окна над часами — это и накладки анимации: их не считаем чужими при проверке порядка
        let mut ours: Vec<HWND> = self.faces.iter().map(|f| f.hwnd).collect();
        ours.extend(anim_windows());
        for i in 0..self.faces.len() {
            let mi = self.faces[i].mon;
            let w = if weather_on.contains(&mi) { weather } else { None };
            self.render_face(
                i,
                &ours,
                &Job {
                    cfg,
                    st: &st,
                    m: mons[mi],
                    show_clock: clock_on.contains(&mi),
                    weather: w,
                },
            );
        }
        // кэш размытия под слоями, которые больше не рисуются (часы убрали с монитора, погоду выключили), — не держим
        self.blur_cache
            .retain(|((m, wx), _)| if *wx { weather_on.contains(m) } else { clock_on.contains(m) });
    }

    /// Готовит один слой (часы или погоду) для монитора: пиксели и место внутри окна монитора.
    fn layer(&mut self, cfg: &Config, st: &SysTime, m: Mon, mon_idx: usize, weather: Option<&Weather>) -> Option<(Vec<u32>, RECT)> {
        let (mon, work) = (m.rect, m.work);
        let area = (mon.right - mon.left, mon.bottom - mon.top);
        let make = |c: &Config, fonts: &mut FontStore| match weather {
            Some(w) => compose_weather(c, st, area, fonts, w),
            None => compose(c, st, area, fonts),
        };
        let mut fr = make(cfg, &mut self.fonts)?;
        let where_ = |fr: &Frame| match weather {
            Some(_) => place_at(fr, area, work, cfg.weather_position, 0, 0),
            None => place(cfg, fr, area, work),
        };
        let (mut x, mut y) = where_(&fr);
        let file = crate::bg::file_for(&self.cache, mon_idx);
        let can_read = self.bg_ready && self.opaque;
        // что под текстом: доли светлого и тёмного (нужно для «авто»-цвета и «авто»-подложки)
        let (light, dark) = if can_read && (cfg.color == COLOR_AUTO || cfg.backdrop == Backdrop::Auto) {
            let tl = (
                x - mon.left + (fr.text.left - fr.all.left),
                y - mon.top + (fr.text.top - fr.all.top),
            );
            crate::bg::luma_split(&file, tl.0, tl.1, fr.text.right - fr.text.left, fr.text.bottom - fr.text.top).unwrap_or((0.0, 1.0))
        } else {
            (0.0, 1.0)
        };
        let mixed = light > 0.15 && dark > 0.15;
        let plate_on = can_read && (cfg.backdrop == Backdrop::On || (cfg.backdrop == Backdrop::Auto && mixed));
        // цвет «авто»: с подложкой текст белый; без неё — тёмный на светлом, белый с ореолом на пёстром
        if cfg.color == COLOR_AUTO && can_read && !plate_on {
            if let Some(c) = auto_recolor(cfg, light, dark) {
                if let Some(f2) = make(&c, &mut self.fonts) {
                    fr = f2;
                    // у нового кадра другие поля (ореол, тень) — место считаем заново, чтобы текст не сдвинулся
                    (x, y) = where_(&fr);
                }
            }
        }
        // подложка: тёмное стекло под светлым текстом, светлое — под тёмным
        let text_dark = cfg.color != COLOR_AUTO && luma(cfg.color) < 110;
        let plate = if plate_on {
            Some(Plate::for_height(area.1, !text_dark, cfg.backdrop_opacity))
        } else {
            None
        };
        let reader = |rx: i32, ry: i32, rw: i32, rh: i32, out: &mut [u32]| crate::bg::read_rect(&file, rx, ry, rw, rh, out);
        // Кэш размытых обоев держим, только когда он окупается: часы обновляются каждую секунду
        // или открыто окно настроек (там щелчки часто перерисовывают часы). Иначе — память дороже.
        let slot = (mon_idx, weather.is_some());
        let keep = plate.is_some() && (cfg.every_second() || settings_window_open());
        let cache = self.blur_slot(slot, keep, &file);
        // координаты слоя — внутри монитора (как и файл фона)
        Some(make_layer(&fr, x - mon.left, y - mon.top, plate.as_ref(), &reader, cache))
    }

    /// Кэш размытых обоев для слоя `slot` (монитор, погода ли). Держим его, только когда он окупается
    /// (`keep`); иначе запись убираем. Возвращает кэш и «какие обои» (метку файла фона).
    fn blur_slot(&mut self, slot: (usize, bool), keep: bool, file: &std::path::Path) -> Option<(&mut BlurCache, u64)> {
        if !keep {
            self.blur_cache.retain(|(s, _)| *s != slot);
            if self.blur_cache.is_empty() {
                self.blur_cache.shrink_to_fit();
            }
            return None;
        }
        // «какие обои»: время изменения и размер файла фона — сменились обои, сменились и они
        let id = std::fs::metadata(file)
            .map(|m| {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                t ^ m.len().rotate_left(32)
            })
            .unwrap_or(0);
        let i = match self.blur_cache.iter().position(|(s, _)| *s == slot) {
            Some(i) => i,
            None => {
                self.blur_cache.push((slot, BlurCache::default()));
                self.blur_cache.len() - 1
            }
        };
        Some((&mut self.blur_cache[i].1, id))
    }

    /// Перерисовывает одно окно часов: ставит его на место (и сразу под иконки) и обновляет картинки.
    fn render_face(&mut self, i: usize, ours: &[HWND], job: &Job) {
        let hwnd = self.faces[i].hwnd;
        // Explorer при смене обоев может поднять свой слой поверх часов — ставим их сразу под иконки
        let mut insert_after: HWND = std::ptr::null_mut();
        let mut flags = SWP_NOZORDER | SWP_NOACTIVATE;
        if let Host::Raised { defview, .. } = self.host {
            // SAFETY: right_below указателей не разыменовывает, окна проверяет сама система
            if !defview.is_null() && !unsafe { right_below(defview, hwnd, ours) } {
                insert_after = defview;
                flags = SWP_NOACTIVATE;
            }
        }
        if self.opaque {
            self.render_opaque(i, job, insert_after, flags);
        } else {
            self.render_layered(i, job, insert_after, flags);
        }
    }

    /// Обычная схема: окно = весь монитор и само рисует обои; часы и погода — картинки внутри него.
    fn render_opaque(&mut self, i: usize, job: &Job, insert_after: HWND, flags: u32) {
        let (cfg, mon) = (job.cfg, job.m.rect);
        let hwnd = self.faces[i].hwnd;
        let area = (mon.right - mon.left, mon.bottom - mon.top);
        let mut org = POINT { x: mon.left, y: mon.top };
        // SAFETY: org — локальная структура; parent — окно Explorer (в этой схеме оно всегда есть), hwnd — наше
        unsafe {
            ScreenToClient(self.parent, &mut org);
            SetWindowPos(hwnd, insert_after, org.x, org.y, area.0, area.1, flags);
        }
        let mi = self.faces[i].mon;
        let z = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let (clock, rect) = match job.show_clock {
            true => self.layer(cfg, job.st, job.m, mi, None).unwrap_or((Vec::new(), z)),
            false => (Vec::new(), z),
        };
        let (wx, wrect) = match job.weather {
            Some(w) => self.layer(cfg, job.st, job.m, mi, Some(w)).unwrap_or((Vec::new(), z)),
            None => (Vec::new(), z),
        };
        let (old, wold) = PAINT.with(|all| {
            let mut all = all.borrow_mut();
            match all.iter_mut().find(|p| p.hwnd == hwnd) {
                Some(p) => {
                    let old = (p.rect, p.wrect);
                    p.clock = clock;
                    p.rect = rect;
                    p.wx = wx;
                    p.wrect = wrect;
                    p.opacity = cfg.opacity;
                    old
                }
                None => (rect, wrect),
            }
        });
        if !self.bg_ready {
            return; // покажемся, когда фон будет готов
        }
        let f = &mut self.faces[i];
        // SAFETY: hwnd — наше окно; прямоугольники — локальные значения, живые во время вызова;
        // пустой указатель на прямоугольник значит «всё окно»
        unsafe {
            if !f.visible {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                f.visible = true;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            } else {
                for r in [old, rect, wold, wrect] {
                    if r.right > r.left {
                        InvalidateRect(hwnd, &r, 0);
                    }
                }
            }
            UpdateWindow(hwnd);
        }
    }

    /// Запасная схема (встроиться в рабочий стол не удалось): прозрачное окно только под часы.
    fn render_layered(&mut self, i: usize, job: &Job, insert_after: HWND, flags: u32) {
        let (cfg, mon) = (job.cfg, job.m.rect);
        let hwnd = self.faces[i].hwnd;
        let area = (mon.right - mon.left, mon.bottom - mon.top);
        if !job.show_clock {
            // SAFETY: наше окно; для закрытого окна вызов просто ничего не сделает
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            self.faces[i].visible = false;
            return;
        }
        let Some(fr) = compose(cfg, job.st, area, &mut self.fonts) else {
            return;
        };
        let (x, y) = place(cfg, &fr, area, job.m.work);
        let size = SIZE {
            cx: fr.all.right - fr.all.left,
            cy: fr.all.bottom - fr.all.top,
        };
        let mut pt = POINT { x, y };
        let src = POINT {
            x: fr.all.left,
            y: fr.all.top,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: (cfg.opacity.clamp(10, 100) * 255 / 100) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: pt, size, src и blend — локальные структуры, живые во время вызовов; fr.dc — контекст кадра
        // с выбранной в него картинкой, кадр жив до конца функции; hwnd — наше окно
        unsafe {
            if !self.parent.is_null() {
                ScreenToClient(self.parent, &mut pt);
            }
            SetWindowPos(hwnd, insert_after, pt.x, pt.y, size.cx, size.cy, flags);
            let ok = UpdateLayeredWindow(
                hwnd,
                std::ptr::null_mut(),
                std::ptr::null(),
                &size,
                fr.dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
            if ok == 0 {
                log(&format!("UpdateLayeredWindow ошибка {}", GetLastError()));
            }
            let f = &mut self.faces[i];
            if !f.visible {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                f.visible = true;
            }
        }
    }
}

thread_local! {
    /// Открыто ли сейчас окно настроек (тогда кэш размытых обоев окупается — см. выше). Окно
    /// настроек само сообщает об этом через set_settings_window_open: так часам не нужно знать
    /// про окно настроек. Оба окна и часы живут в одном (главном) потоке.
    static SETTINGS_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Окно настроек открылось (true) или закрылось (false).
pub(crate) fn set_settings_window_open(open: bool) {
    SETTINGS_OPEN.with(|c| c.set(open));
}

fn settings_window_open() -> bool {
    SETTINGS_OPEN.with(|c| c.get())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Position, Style};

    fn cfg() -> Config {
        Config {
            color: COLOR_AUTO,
            halo: false,
            shadow: false,
            ..Config::default()
        }
    }

    // почти всё под текстом светлое — текст тёмный; тень и ореол не трогаем
    #[test]
    fn dark_text_on_light_wallpaper() {
        let c = auto_recolor(&cfg(), 0.9, 0.0).expect("на светлом текст перекрашивается");
        assert_eq!((c.color, c.halo, c.shadow), (0x1C1E22, false, false));
        assert!(luma(c.color) < 110, "тёмный текст получит светлую тень");
        // граница: ровно 70% — ещё не «почти всё»
        assert!(auto_recolor(&cfg(), 0.7, 0.0).is_none());
        assert!(auto_recolor(&cfg(), 0.71, 0.0).is_some());
    }

    // пёстрые обои — белый текст с плотным ореолом (тень включается сама)
    #[test]
    fn halo_on_mixed_wallpaper() {
        let c = auto_recolor(&cfg(), 0.4, 0.4).expect("на пёстром включается ореол");
        assert_eq!((c.color, c.halo, c.shadow), (COLOR_AUTO, true, true));
        assert!(auto_recolor(&cfg(), 0.16, 0.16).is_some());
        // границы: ровно 15% светлого или тёмного — ещё не «пёстро»
        assert!(auto_recolor(&cfg(), 0.15, 0.5).is_none());
        assert!(auto_recolor(&cfg(), 0.5, 0.15).is_none());
    }

    // тёмные и ровные обои — оставляем белый текст с обычной тенью
    #[test]
    fn white_text_on_dark_wallpaper() {
        assert!(auto_recolor(&cfg(), 0.0, 1.0).is_none());
        assert!(auto_recolor(&cfg(), 0.0, 0.0).is_none());
        assert!(auto_recolor(&cfg(), 0.5, 0.0).is_none());
    }

    // светлого больше 70% важнее, чем «пёстро»: тёмный текст без ореола
    #[test]
    fn light_wins_over_mixed() {
        let c = auto_recolor(&cfg(), 0.75, 0.2).unwrap();
        assert_eq!((c.color, c.halo), (0x1C1E22, false));
    }

    // остальные настройки при перекраске не меняются
    #[test]
    fn recolor_keeps_other_settings() {
        let base = Config {
            style: Style::Poster,
            scale: 140,
            position: Position::TopLeft,
            ..cfg()
        };
        let c = auto_recolor(&base, 0.9, 0.0).unwrap();
        assert_eq!((c.style, c.scale, c.position), (Style::Poster, 140, Position::TopLeft));
    }
}
