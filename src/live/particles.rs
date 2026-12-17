// Эффекты-частицы: снег, дождь, звёзды, листопад, светлячки. Движение считаем сами, рисует Direct2D.
use super::Effect;
use crate::util::Rng;
use std::f32::consts::TAU;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_numerics::{Matrix3x2, Vector2};

/// Одна частица: место, скорость, размер, прозрачность и свои фаза/частота/цвет.
#[derive(Clone, Copy, Default)]
struct P {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    a: f32,
    ph: f32, // фаза (покачивание, мерцание, поворот)
    f: f32,  // частота
    c: u8,   // номер цвета
}

#[derive(Default)]
pub(super) struct Particles {
    kind: Option<Effect>,
    w: f32,
    h: f32,
    s: f32, // масштаб от высоты экрана (1.0 = 1080 px)
    list: Vec<P>,
    rng: Option<Rng>,
    shoot: Option<(f32, f32, f32, f32, f32)>, // падающая звезда: x, y, vx, vy, оставшееся время
    next_shoot: f32,
}

impl Particles {
    pub(super) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    fn rnd(&mut self, a: f32, b: f32) -> f32 {
        let r = self.rng.get_or_insert_with(Rng::new);
        a + (b - a) * (r.below(10_000) as f32 / 10_000.0)
    }

    pub(super) fn setup(&mut self, kind: Effect, density: u32, w: f32, h: f32) {
        if self.kind == Some(kind) && self.w == w && self.h == h && self.list.len() == Self::count(kind, density, w, h) {
            return;
        }
        self.kind = Some(kind);
        self.w = w;
        self.h = h;
        self.s = (h / 1080.0).max(0.5);
        self.list.clear();
        self.shoot = None;
        self.next_shoot = 4.0;
        for _ in 0..Self::count(kind, density, w, h) {
            let p = self.spawn(true);
            self.list.push(p);
        }
    }

    /// Сколько частиц: от вида эффекта, «мало/средне/много» и площади экрана.
    fn count(kind: Effect, density: u32, w: f32, h: f32) -> usize {
        let base = match kind {
            Effect::None => 0.0,
            Effect::Snow => 110.0,
            Effect::Rain => 150.0,
            Effect::Stars => 110.0,
            Effect::Leaves => 22.0,
            Effect::Fireflies => 32.0,
        };
        let mul = [0.5, 1.0, 1.9][(density.clamp(1, 3) - 1) as usize];
        (base * mul * (w * h / (1920.0 * 1080.0)).sqrt()).round() as usize
    }

    /// Новая частица; `anywhere` — в случайном месте экрана (при запуске), иначе — над экраном.
    fn spawn(&mut self, anywhere: bool) -> P {
        let (w, h, s) = (self.w, self.h, self.s);
        let x = self.rnd(0.0, w);
        let top = if anywhere {
            self.rnd(0.0, h)
        } else {
            self.rnd(-0.1 * h, -0.01 * h)
        };
        match self.kind.unwrap_or(Effect::None) {
            Effect::Snow => {
                let r = self.rnd(1.3, 4.2) * s;
                let vy = (18.0 + r / s * 13.0) * s;
                P {
                    x,
                    y: top,
                    vx: 0.0,
                    vy,
                    r,
                    a: self.rnd(0.45, 0.9),
                    ph: self.rnd(0.0, TAU),
                    f: self.rnd(0.3, 0.9),
                    c: 0,
                }
            }
            Effect::Rain => {
                let vy = self.rnd(950.0, 1400.0) * s;
                P {
                    x: x - 0.12 * h,
                    y: top,
                    vx: vy * 0.12,
                    vy,
                    r: self.rnd(16.0, 32.0) * s,
                    a: self.rnd(0.18, 0.4),
                    ph: 0.0,
                    f: 0.0,
                    c: 0,
                }
            }
            Effect::Stars => P {
                x,
                y: self.rnd(0.0, h),
                vx: 0.0,
                vy: 0.0,
                r: self.rnd(0.6, 1.9) * s,
                a: self.rnd(0.35, 0.95),
                ph: self.rnd(0.0, TAU),
                f: self.rnd(0.4, 1.6),
                c: 0,
            },
            Effect::Leaves => P {
                x,
                y: top,
                vx: self.rnd(-15.0, 25.0) * s,
                vy: self.rnd(45.0, 95.0) * s,
                r: self.rnd(6.0, 10.0) * s,
                a: self.rnd(0.75, 0.95),
                ph: self.rnd(0.0, TAU),
                f: self.rnd(0.4, 1.1),
                c: self.rnd(0.0, 4.0) as u8,
            },
            Effect::Fireflies => P {
                x,
                y: self.rnd(0.25 * h, h),
                vx: self.rnd(-18.0, 18.0) * s,
                vy: self.rnd(-12.0, 12.0) * s,
                r: self.rnd(1.6, 2.8) * s,
                a: 1.0,
                ph: self.rnd(0.0, TAU),
                f: self.rnd(0.3, 0.8),
                c: 0,
            },
            Effect::None => P::default(),
        }
    }

    pub(super) fn step(&mut self, dt: f32, t: f32) {
        let (w, h) = (self.w, self.h);
        let kind = self.kind.unwrap_or(Effect::None);
        for i in 0..self.list.len() {
            let mut p = self.list[i];
            match kind {
                Effect::Snow => {
                    p.y += p.vy * dt;
                    p.x += (p.ph + t * p.f).sin() * 18.0 * self.s * dt;
                }
                Effect::Rain | Effect::Leaves => {
                    p.y += p.vy * dt;
                    p.x += p.vx * dt
                        + if kind == Effect::Leaves {
                            (p.ph + t * p.f).sin() * 40.0 * self.s * dt
                        } else {
                            0.0
                        };
                }
                Effect::Fireflies => {
                    // медленно блуждают и плавно меняют направление
                    let turn = (p.ph + t * 0.37).sin() * 0.9;
                    let (c, s) = (turn.cos(), turn.sin());
                    p.x += (p.vx * c - p.vy * s) * dt;
                    p.y += (p.vx * s + p.vy * c) * dt;
                    if p.x < -20.0 || p.x > w + 20.0 || p.y < 0.15 * h || p.y > h + 20.0 {
                        p.vx = -p.vx;
                        p.vy = -p.vy;
                    }
                }
                _ => {}
            }
            // улетела за экран — новая сверху
            if matches!(kind, Effect::Snow | Effect::Rain | Effect::Leaves) && (p.y > h + 40.0 || p.x > w + 0.2 * h || p.x < -0.2 * h) {
                p = self.spawn(false);
            }
            self.list[i] = p;
        }
        // звёзды: иногда падающая звезда
        if kind == Effect::Stars {
            if let Some(sh) = &mut self.shoot {
                sh.0 += sh.2 * dt;
                sh.1 += sh.3 * dt;
                sh.4 -= dt;
                if sh.4 <= 0.0 {
                    self.shoot = None;
                }
            } else {
                self.next_shoot -= dt;
                if self.next_shoot <= 0.0 {
                    let (x, y) = (self.rnd(0.1 * w, 0.8 * w), self.rnd(0.03 * h, 0.35 * h));
                    let v = self.rnd(700.0, 1000.0) * self.s;
                    self.shoot = Some((x, y, v * 0.85, v * 0.45, 0.7));
                    self.next_shoot = self.rnd(6.0, 14.0);
                }
            }
        }
    }

    pub(super) fn draw(&self, dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, t: f32) {
        let color = |r: f32, g: f32, b: f32, a: f32| D2D1_COLOR_F { r, g, b, a };
        let ell = |x: f32, y: f32, rx: f32, ry: f32| D2D1_ELLIPSE {
            point: Vector2 { x, y },
            radiusX: rx,
            radiusY: ry,
        };
        // SAFETY: вызовы Direct2D у живых объектов (контекст и кисть держит вызывающий, между BeginDraw и EndDraw);
        // все параметры — локальные значения
        unsafe {
            match self.kind.unwrap_or(Effect::None) {
                Effect::Snow => {
                    for p in &self.list {
                        brush.SetColor(&color(1.0, 1.0, 1.0, p.a));
                        dc.FillEllipse(&ell(p.x, p.y, p.r, p.r), brush);
                    }
                }
                Effect::Rain => {
                    for p in &self.list {
                        brush.SetColor(&color(0.78, 0.85, 0.95, p.a));
                        let k = p.r / p.vy.max(1.0);
                        dc.DrawLine(
                            Vector2 { x: p.x, y: p.y },
                            Vector2 {
                                x: p.x - p.vx * k,
                                y: p.y - p.vy * k,
                            },
                            brush,
                            1.3 * self.s,
                            None,
                        );
                    }
                }
                Effect::Stars => {
                    for p in &self.list {
                        let tw = 0.55 + 0.45 * (p.ph + t * p.f * 2.0).sin();
                        brush.SetColor(&color(1.0, 0.97, 0.9, p.a * tw));
                        dc.FillEllipse(&ell(p.x, p.y, p.r, p.r), brush);
                    }
                    if let Some((x, y, vx, vy, left)) = self.shoot {
                        // хвост из нескольких отрезков, к концу тоньше и прозрачнее
                        let len = 0.12;
                        for k in 0..6 {
                            let (a0, a1) = (k as f32 / 6.0, (k + 1) as f32 / 6.0);
                            let fade = (1.0 - a0) * (left / 0.7).clamp(0.0, 1.0);
                            brush.SetColor(&color(1.0, 1.0, 1.0, 0.85 * fade));
                            dc.DrawLine(
                                Vector2 {
                                    x: x - vx * len * a0,
                                    y: y - vy * len * a0,
                                },
                                Vector2 {
                                    x: x - vx * len * a1,
                                    y: y - vy * len * a1,
                                },
                                brush,
                                (2.2 - a0 * 1.6) * self.s,
                                None,
                            );
                        }
                    }
                }
                Effect::Leaves => {
                    const PAL: [(f32, f32, f32); 4] = [(0.86, 0.42, 0.12), (0.78, 0.24, 0.12), (0.93, 0.68, 0.18), (0.62, 0.45, 0.16)];
                    for p in &self.list {
                        let (r, g, b) = PAL[(p.c as usize) % 4];
                        brush.SetColor(&color(r, g, b, p.a));
                        // лист кружится: поворот вокруг центра
                        let ang = p.ph + t * p.f * 2.2;
                        let (c, s) = (ang.cos(), ang.sin());
                        let m = Matrix3x2 {
                            m11: c,
                            m12: s,
                            m21: -s,
                            m22: c,
                            m31: p.x - c * p.x + s * p.y,
                            m32: p.y - s * p.x - c * p.y,
                        };
                        dc.SetTransform(&m);
                        dc.FillEllipse(
                            &ell(p.x, p.y, p.r, p.r * 0.45 * (0.35 + 0.65 * (t * p.f * 3.0 + p.ph).cos().abs())),
                            brush,
                        );
                    }
                    dc.SetTransform(&Matrix3x2::identity());
                }
                Effect::Fireflies => {
                    for p in &self.list {
                        let blink = (0.5 + 0.5 * (p.ph + t * p.f * 3.0).sin()).powf(2.0);
                        // мягкое свечение вокруг и яркая точка
                        brush.SetColor(&color(0.85, 1.0, 0.45, 0.10 * blink));
                        dc.FillEllipse(&ell(p.x, p.y, p.r * 5.0, p.r * 5.0), brush);
                        brush.SetColor(&color(0.85, 1.0, 0.45, 0.22 * blink));
                        dc.FillEllipse(&ell(p.x, p.y, p.r * 2.4, p.r * 2.4), brush);
                        brush.SetColor(&color(1.0, 1.0, 0.75, 0.95 * blink));
                        dc.FillEllipse(&ell(p.x, p.y, p.r, p.r), brush);
                    }
                }
                Effect::None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Effect; 5] = [Effect::Snow, Effect::Rain, Effect::Stars, Effect::Leaves, Effect::Fireflies];

    fn made(kind: Effect, density: u32, w: f32, h: f32) -> Particles {
        let mut p = Particles::default();
        p.setup(kind, density, w, h);
        p
    }

    #[test]
    fn count_by_effect_and_density() {
        let n = |kind, density| Particles::count(kind, density, 1920.0, 1080.0);
        // «средне» на экране 1920×1080 — базовое число
        assert_eq!(ALL.map(|kind| n(kind, 2)), [110, 150, 110, 22, 32]);
        // «мало» — половина, «много» — почти вдвое
        assert_eq!((n(Effect::Snow, 1), n(Effect::Snow, 3)), (55, 209));
        // плотность вне 1..3 приводится к краю
        assert_eq!((n(Effect::Snow, 0), n(Effect::Snow, 99)), (55, 209));
        assert_eq!(n(Effect::None, 3), 0);
    }

    // число частиц растёт как корень из площади: на 4K (площадь ×4) их вдвое больше, а не вчетверо
    #[test]
    fn count_by_screen_size() {
        assert_eq!(Particles::count(Effect::Snow, 2, 3840.0, 2160.0), 220);
        assert_eq!(Particles::count(Effect::Rain, 2, 960.0, 540.0), 75);
        assert_eq!(Particles::count(Effect::Rain, 2, 0.0, 0.0), 0);
    }

    #[test]
    fn setup_fills_the_screen() {
        for kind in ALL {
            let p = made(kind, 2, 1920.0, 1080.0);
            assert_eq!(p.list.len(), Particles::count(kind, 2, 1920.0, 1080.0), "{kind:?}");
            assert!(!p.is_empty());
            for q in &p.list {
                // при запуске частицы уже на экране (дождь сдвинут влево на свой наклон), а не все сверху
                assert!(
                    (-0.13 * 1080.0..=1920.0).contains(&q.x) && (0.0..=1080.0).contains(&q.y),
                    "{kind:?}: ({}, {})",
                    q.x,
                    q.y
                );
                assert!(q.r > 0.0 && q.a > 0.0 && q.a <= 1.0 && q.ph >= 0.0 && q.ph <= TAU, "{kind:?}");
            }
        }
        assert!(made(Effect::None, 3, 1920.0, 1080.0).is_empty());
        assert!(Particles::default().is_empty());
    }

    // те же настройки — частицы не пересоздаются (иначе картинка «прыгала» бы при каждом сообщении)
    #[test]
    fn setup_keeps_particles_when_nothing_changed() {
        let mut p = made(Effect::Snow, 2, 1920.0, 1080.0);
        let before: Vec<(f32, f32)> = p.list.iter().map(|q| (q.x, q.y)).collect();
        p.setup(Effect::Snow, 2, 1920.0, 1080.0);
        assert_eq!(p.list.iter().map(|q| (q.x, q.y)).collect::<Vec<_>>(), before);
        // другая плотность, эффект или размер экрана — собираем заново
        p.setup(Effect::Snow, 3, 1920.0, 1080.0);
        assert_eq!(p.list.len(), 209);
        p.setup(Effect::Leaves, 3, 1920.0, 1080.0);
        assert_eq!((p.list.len(), p.kind), (42, Some(Effect::Leaves)));
        p.setup(Effect::Leaves, 3, 3840.0, 2160.0);
        assert_eq!((p.list.len(), p.s), (84, 2.0));
    }

    // размер частиц — от высоты экрана, но меньше половины от обычного не бывает
    #[test]
    fn scale_from_height() {
        assert_eq!(made(Effect::Snow, 1, 1920.0, 1080.0).s, 1.0);
        assert_eq!(made(Effect::Snow, 1, 2560.0, 1440.0).s, 1440.0 / 1080.0);
        assert_eq!(made(Effect::Snow, 1, 640.0, 360.0).s, 0.5);
    }

    #[test]
    fn snow_and_rain_fall_down() {
        for kind in [Effect::Snow, Effect::Rain, Effect::Leaves] {
            let mut p = made(kind, 2, 1920.0, 1080.0);
            let before: Vec<f32> = p.list.iter().map(|q| q.y).collect();
            p.step(0.01, 0.0);
            // за один короткий кадр каждая частица либо опустилась, либо (вылетев за экран) появилась сверху
            for (q, y0) in p.list.iter().zip(&before) {
                assert!(q.y > *y0 || q.y < 0.0, "{kind:?}: было {y0}, стало {}", q.y);
            }
            assert_eq!(p.list.len(), before.len());
        }
    }

    // сколько бы ни шло время, частицы не разбегаются и не теряются: вылетевшие заменяются новыми
    #[test]
    fn particles_stay_near_screen() {
        let (w, h) = (1920.0f32, 1080.0f32);
        for kind in ALL {
            let mut p = made(kind, 3, w, h);
            let n = p.list.len();
            let mut t = 0.0;
            for _ in 0..2000 {
                p.step(1.0 / 60.0, t);
                t += 1.0 / 60.0;
            }
            assert_eq!(p.list.len(), n, "{kind:?}");
            for q in &p.list {
                assert!(q.x.is_finite() && q.y.is_finite(), "{kind:?}");
                // запас: частица проверяется после шага, так что может чуть вылететь за границу замены
                assert!(
                    (-0.3 * h..=w + 0.3 * h).contains(&q.x) && (-0.2 * h..=h + 0.1 * h).contains(&q.y),
                    "{kind:?}: ({}, {})",
                    q.x,
                    q.y
                );
            }
        }
    }

    #[test]
    fn stars_stand_still_and_one_shoots() {
        let mut p = made(Effect::Stars, 2, 1920.0, 1080.0);
        let before: Vec<(f32, f32)> = p.list.iter().map(|q| (q.x, q.y)).collect();
        assert!(p.shoot.is_none());
        // первая падающая звезда — через 4 секунды
        for _ in 0..39 {
            p.step(0.1, 0.0);
        }
        assert!(p.shoot.is_none());
        p.step(0.2, 0.0);
        let (x, y, vx, vy, left) = p.shoot.expect("звезда полетела");
        assert!((0.1 * 1920.0..=0.8 * 1920.0).contains(&x) && (0.03 * 1080.0..=0.35 * 1080.0).contains(&y));
        assert!(vx > 0.0 && vy > 0.0 && left == 0.7, "летит вправо-вниз");
        assert!((6.0..=14.0).contains(&p.next_shoot), "следующая — через 6–14 секунд");
        // летит 0,7 секунды и гаснет; сами звёзды всё это время на месте
        p.step(0.5, 0.0);
        let now = p.shoot.expect("ещё летит");
        assert!(now.0 > x && now.1 > y);
        p.step(0.3, 0.0);
        assert!(p.shoot.is_none());
        assert_eq!(p.list.iter().map(|q| (q.x, q.y)).collect::<Vec<_>>(), before);
    }

    // эффекта нет — шаг ничего не делает и не падает
    #[test]
    fn empty_effect_steps_safely() {
        let mut p = Particles::default();
        p.step(0.016, 1.0);
        assert!(p.is_empty() && p.shoot.is_none());
        let mut p = made(Effect::None, 2, 1920.0, 1080.0);
        p.step(0.016, 1.0);
        assert!(p.is_empty());
    }
}
