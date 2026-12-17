// Обмен между главной программой и процессом живых обоев.
// Туда (стандартный ввод процесса) — двоичные сообщения с настройками и картинками часов: encode / decode.
// Обратно (стандартный вывод) — короткие строки новостей «SURF <окно> <ключ>» и «DROP <окно>».
use super::{Effect, Face, Layer, Mode, Settings};
use std::path::PathBuf;
use std::sync::Arc;

/// Что процесс живых обоев сообщает главной программе.
#[derive(Debug, PartialEq)]
pub(super) enum Note {
    Surface(isize, isize), // окно монитора, ключ поверхности (уже в нашем процессе)
    Drop(isize),           // окно монитора: слой больше не показывать
    Exit,                  // процесс закрылся
}

/// Разбирает строку новостей процесса живых обоев. Непонятные строки — None (их просто пропускаем).
pub(super) fn parse_note(line: &str) -> Option<Note> {
    let mut it = line.split_whitespace();
    let (cmd, a, b) = (
        it.next(),
        it.next().and_then(|v| v.parse::<isize>().ok()),
        it.next().and_then(|v| v.parse::<isize>().ok()),
    );
    match (cmd, a, b) {
        (Some("SURF"), Some(f), Some(h)) => Some(Note::Surface(f, h)),
        (Some("DROP"), Some(f), _) => Some(Note::Drop(f)),
        _ => None,
    }
}

/// Строка «готова поверхность для окна монитора»: ключ уже продублирован в главную программу.
pub(super) fn surf_line(face: isize, key: isize) -> String {
    format!("SURF {face} {key}")
}

/// Строка «слой окна монитора больше не показывать».
pub(super) fn drop_line(face: isize) -> String {
    format!("DROP {face}")
}

// ---- сообщение для процесса живых обоев: длина, затем поля по порядку (little-endian) ----
/// Собирает сообщение: первые 4 байта — длина остального.
pub(super) fn encode(s: &Settings, faces: &[Face]) -> Vec<u8> {
    let mut b: Vec<u8> = vec![0; 4];
    let (mode, effect, path) = match &s.mode {
        Mode::Off => (0u8, Effect::None, String::new()),
        Mode::Effects(e) => (1, *e, String::new()),
        Mode::Video(p) => (2, Effect::None, p.to_string_lossy().into_owned()),
    };
    b.push(mode);
    b.push(effect as u8);
    b.extend_from_slice(&s.density.to_le_bytes());
    b.push(s.span as u8);
    b.push(s.pause_battery as u8);
    b.extend_from_slice(&(path.len() as u32).to_le_bytes());
    b.extend_from_slice(path.as_bytes());
    b.extend_from_slice(&(faces.len() as u32).to_le_bytes());
    let rect = |b: &mut Vec<u8>, r: (i32, i32, i32, i32)| {
        for v in [r.0, r.1, r.2, r.3] {
            b.extend_from_slice(&v.to_le_bytes());
        }
    };
    for f in faces {
        b.extend_from_slice(&(f.hwnd as i64).to_le_bytes());
        rect(&mut b, f.rect);
        b.extend_from_slice(&(f.layers.len() as u32).to_le_bytes());
        for l in &f.layers {
            rect(&mut b, l.rect);
            b.extend_from_slice(&l.opacity.to_le_bytes());
            b.extend_from_slice(&(l.px.len() as u32).to_le_bytes());
            for p in l.px.iter() {
                b.extend_from_slice(&p.to_le_bytes());
            }
        }
    }
    let n = (b.len() - 4) as u32;
    b[..4].copy_from_slice(&n.to_le_bytes());
    b
}

/// Сколько окон (мониторов) и картинок на окно принимаем из сообщения. В жизни картинок две:
/// часы и погода.
const MAX_FACES: usize = 16;
const MAX_LAYERS: usize = 8;

/// Самое длинное сообщение, которое процесс живых обоев согласен читать (без первых 4 байт длины).
/// Считаем от настоящих размеров: на каждый монитор в сообщении до двух картинок (часы и погода),
/// каждая не больше самого монитора, по 4 байта на точку. Монитор 4K (3840×2160) — это 33 МБ на
/// картинку; предел — два таких монитора, целиком закрытых обеими картинками (133 МБ), плюс заголовки.
/// Обычное сообщение в десятки раз меньше: картинка часов — полоска, а не весь экран.
pub(super) const MAX_MESSAGE: usize = 2 * 2 * (3840 * 2160 * 4) + 64 * 1024;

/// Примет ли процесс живых обоев сообщение с таким содержимым (длина без первых 4 байт)?
fn payload_fits(len: usize) -> bool {
    len <= MAX_MESSAGE
}

/// Примет ли процесс живых обоев готовое сообщение из encode (с 4 байтами длины впереди)?
/// Отправлять то, что он заведомо отвергнет, нельзя: он сочтёт канал испорченным и закроется.
pub(super) fn fits(message: &[u8]) -> bool {
    payload_fits(message.len().saturating_sub(4))
}

/// Читает из канала одно сообщение в `buf` (без первых 4 байт длины). false — канал закрыт, сообщение
/// оборвано или длина больше MAX_MESSAGE (это уже не наше сообщение: дальше читать бессмысленно).
///
/// Память под сообщение берётся по мере прихода данных, а не сразу по числу из первых 4 байт:
/// если числу верить нельзя (сбой в канале), то под «сообщение» на сотню мегабайт, которое никогда
/// не придёт, раньше сразу выделялся и держался буфер такого размера.
pub(super) fn read_message(inp: &mut impl std::io::Read, buf: &mut Vec<u8>) -> bool {
    use std::io::Read;
    buf.clear();
    let mut len = [0u8; 4];
    if inp.read_exact(&mut len).is_err() {
        return false;
    }
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_MESSAGE {
        return false;
    }
    matches!(inp.take(n as u64).read_to_end(buf), Ok(got) if got == n)
}

/// Разбирает сообщение (без первых 4 байт длины). На любом мусоре и на оборванном сообщении возвращает
/// None, а не падает; память берёт только под то, что реально есть в `b` (длины из сообщения сверяются
/// с его размером до выделения). Окон — не больше MAX_FACES, картинок на окно — не больше MAX_LAYERS:
/// лишние окна (они в конце сообщения) и лишние картинки пропускаются, остальное читается как обычно.
pub(super) fn decode(b: &[u8]) -> Option<(Settings, Vec<Face>)> {
    let mut pos = 0usize;
    let mut take = |n: usize| -> Option<&[u8]> {
        let s = b.get(pos..pos.checked_add(n)?)?;
        pos += n;
        Some(s)
    };
    let mode = take(1)?[0];
    let effect = match take(1)?[0] {
        1 => Effect::Snow,
        2 => Effect::Rain,
        3 => Effect::Stars,
        4 => Effect::Leaves,
        5 => Effect::Fireflies,
        _ => Effect::None,
    };
    let u32_ = |s: &[u8]| u32::from_le_bytes(s.try_into().unwrap_or([0; 4]));
    let i32_ = |s: &[u8]| i32::from_le_bytes(s.try_into().unwrap_or([0; 4]));
    let density = u32_(take(4)?).clamp(1, 3);
    let span = take(1)?[0] != 0;
    let pause_battery = take(1)?[0] != 0;
    let plen = u32_(take(4)?) as usize;
    let path = String::from_utf8(take(plen)?.to_vec()).ok()?;
    let mode = match mode {
        1 => Mode::Effects(effect),
        2 => Mode::Video(PathBuf::from(path)),
        _ => Mode::Off,
    };
    let nf = u32_(take(4)?) as usize;
    let mut faces = Vec::new();
    for _ in 0..nf.min(MAX_FACES) {
        let hwnd = i64::from_le_bytes(take(8)?.try_into().ok()?) as isize;
        let mut r = [0i32; 4];
        for v in r.iter_mut() {
            *v = i32_(take(4)?);
        }
        let nl = u32_(take(4)?) as usize;
        let mut layers = Vec::new();
        // Проходим по всем картинкам, сколько бы их ни заявили: если остановиться на восьмой, байты
        // остальных были бы приняты за следующее окно. Лишние только пропускаем — память под них
        // не берём. Зациклиться на выдуманном числе нельзя: каждая картинка забирает из сообщения
        // не меньше 24 байт, и на первой же нехватке разбор заканчивается.
        for index in 0..nl {
            let mut lr = [0i32; 4];
            for v in lr.iter_mut() {
                *v = i32_(take(4)?);
            }
            let opacity = sane_opacity(f32::from_le_bytes(take(4)?.try_into().ok()?));
            let n = u32_(take(4)?) as usize;
            let raw = take(n.checked_mul(4)?)?;
            if index >= MAX_LAYERS {
                continue;
            }
            let px: Vec<u32> = raw.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
            layers.push(Layer {
                px: Arc::new(px),
                rect: (lr[0], lr[1], lr[2], lr[3]),
                opacity,
            });
        }
        faces.push(Face {
            hwnd,
            rect: (r[0], r[1], r[2], r[3]),
            layers,
        });
    }
    Some((
        Settings {
            mode,
            density,
            span,
            pause_battery,
        },
        faces,
    ))
}

/// Непрозрачность картинки из сообщения — всегда число от 0 до 1. «Не число» (NaN) сравнения
/// не проходит ни с чем, и clamp оставляет его как есть — дальше оно попало бы в расчёт цвета.
/// Такую картинку показываем непрозрачной: пропавшие с экрана часы хуже слишком ярких.
fn sane_opacity(v: f32) -> f32 {
    if v.is_nan() {
        1.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Свой простой генератор «случайных» чисел: тесты должны идти одинаково при каждом запуске.
    struct Xor(u64);

    impl Xor {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
        fn bytes(&mut self, n: usize) -> Vec<u8> {
            (0..n).map(|_| (self.next() >> 24) as u8).collect()
        }
    }

    fn layer(n: usize, opacity: f32) -> Layer {
        Layer {
            px: Arc::new((0..n as u32).map(|i| i.wrapping_mul(0x9E37_79B9)).collect()),
            rect: (10, 20, 10 + n as i32, 21),
            opacity,
        }
    }

    fn face(hwnd: isize, layers: Vec<Layer>) -> Face {
        Face {
            hwnd,
            rect: (-1920, 0, 0, 1080),
            layers,
        }
    }

    fn video(path: &str) -> Settings {
        Settings {
            mode: Mode::Video(PathBuf::from(path)),
            density: 2,
            span: true,
            pause_battery: false,
        }
    }

    /// Туда и обратно: сообщение без первых 4 байт длины должно разобраться.
    fn round_trip(s: &Settings, faces: &[Face]) -> (Settings, Vec<Face>) {
        let b = encode(s, faces);
        assert_eq!(
            u32::from_le_bytes(b[..4].try_into().unwrap()) as usize,
            b.len() - 4,
            "длина в заголовке"
        );
        decode(&b[4..]).expect("своё сообщение разбирается")
    }

    fn same_faces(a: &[Face], b: &[Face]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| {
                let layers = x
                    .layers
                    .iter()
                    .zip(&y.layers)
                    .all(|(l, m)| l.rect == m.rect && l.opacity == m.opacity && l.px == m.px);
                x.hwnd == y.hwnd && x.rect == y.rect && x.layers.len() == y.layers.len() && layers
            })
    }

    /// Что разбор обязан соблюдать на любом входе: память — только под то, что есть в сообщении.
    fn check_limits(input: &[u8], out: &(Settings, Vec<Face>)) {
        let (s, faces) = out;
        assert!((1..=3).contains(&s.density));
        assert!(faces.len() <= 16);
        let mut px_bytes = 0usize;
        for f in faces {
            assert!(f.layers.len() <= 8);
            for l in &f.layers {
                assert!((0.0..=1.0).contains(&l.opacity), "непрозрачность {}", l.opacity);
                px_bytes += l.px.len() * 4;
            }
        }
        assert!(px_bytes <= input.len(), "точек больше, чем байтов в сообщении");
        if let Mode::Video(p) = &s.mode {
            assert!(p.as_os_str().len() <= input.len());
        }
    }

    #[test]
    fn message() {
        let s = Settings {
            mode: Mode::Video(PathBuf::from("C:\\Видео\\море.mp4")),
            density: 3,
            span: true,
            pause_battery: false,
        };
        let f = vec![Face {
            hwnd: 0x1234,
            rect: (-1920, 0, 0, 1080),
            layers: vec![Layer {
                px: Arc::new(vec![0xFF00_00FF, 7]),
                rect: (10, 20, 12, 21),
                opacity: 0.5,
            }],
        }];
        let b = encode(&s, &f);
        assert_eq!(u32::from_le_bytes(b[..4].try_into().unwrap()) as usize, b.len() - 4);
        let (s2, f2) = decode(&b[4..]).unwrap();
        assert!(s2 == s);
        assert_eq!(
            (f2[0].hwnd, f2[0].rect, f2[0].layers[0].rect, f2[0].layers[0].opacity),
            (0x1234, (-1920, 0, 0, 1080), (10, 20, 12, 21), 0.5)
        );
        assert_eq!(*f2[0].layers[0].px, vec![0xFF00_00FF, 7]);
        // обрезанное сообщение не разбирается
        assert!(decode(&b[4..b.len() - 3]).is_none());
        let fx = Settings {
            mode: Mode::Effects(Effect::Fireflies),
            density: 1,
            span: false,
            pause_battery: true,
        };
        assert!(decode(&encode(&fx, &[])[4..]).unwrap().0 == fx);
    }

    #[test]
    fn every_mode_round_trips() {
        let off = Settings {
            mode: Mode::Off,
            density: 1,
            span: false,
            pause_battery: false,
        };
        assert!(round_trip(&off, &[]).0 == off);
        for e in [
            Effect::None,
            Effect::Snow,
            Effect::Rain,
            Effect::Stars,
            Effect::Leaves,
            Effect::Fireflies,
        ] {
            for density in 1..=3 {
                for (span, pause_battery) in [(false, false), (true, false), (false, true), (true, true)] {
                    let s = Settings {
                        mode: Mode::Effects(e),
                        density,
                        span,
                        pause_battery,
                    };
                    assert!(round_trip(&s, &[]).0 == s, "эффект {e:?}, плотность {density}");
                }
            }
        }
        for path in [
            "C:\\v.mp4",
            "D:\\Мои видео\\ночной город (4K).webm",
            "\\\\server\\share\\клип.mkv",
            "",
        ] {
            assert!(round_trip(&video(path), &[]).0 == video(path), "путь «{path}»");
        }
    }

    #[test]
    fn faces_and_layers_round_trip() {
        let faces = vec![
            face(0x1234, vec![layer(6, 1.0), layer(0, 0.25)]),
            face(-7, vec![]),
            // номер окна — 64 бита: старшие разряды не теряются
            face(0x7FFF_0000_1234_5678, vec![layer(300, 0.0)]),
            Face {
                hwnd: 1,
                rect: (i32::MIN, -1, i32::MAX, 0),
                layers: vec![Layer {
                    px: Arc::new(vec![u32::MAX, 0]),
                    rect: (-5, -6, 7, 8),
                    opacity: 0.7,
                }],
            },
        ];
        let (s, back) = round_trip(&video("C:\\v.mp4"), &faces);
        assert!(s == video("C:\\v.mp4"));
        assert!(same_faces(&faces, &back));
        check_limits(&encode(&s, &faces)[4..], &(s, back));
    }

    // то, что в сообщение не помещается по правилам, при разборе приводится к допустимому
    #[test]
    fn out_of_range_values_are_clamped() {
        let s = |density| Settings {
            mode: Mode::Effects(Effect::Snow),
            density,
            span: false,
            pause_battery: false,
        };
        assert_eq!(round_trip(&s(0), &[]).0.density, 1);
        assert_eq!(round_trip(&s(99), &[]).0.density, 3);
        let faces = [face(1, vec![layer(1, 7.5), layer(1, -2.0)])];
        let back = round_trip(&s(2), &faces).1;
        assert_eq!((back[0].layers[0].opacity, back[0].layers[1].opacity), (1.0, 0.0));
        // окон — не больше 16: лишние (в конце сообщения) отбрасываются
        let many: Vec<Face> = (0..20).map(|i| face(i, (0..8).map(|n| layer(n, 0.5)).collect())).collect();
        let back = round_trip(&s(2), &many).1;
        assert!(same_faces(&back, &many[..16]));
    }

    // Картинок на окно — не больше 8 (в жизни их две: часы и погода). Лишние пропускаются, а всё,
    // что идёт после них, читается как обычно: раньше байты лишних картинок разбор принимал
    // за следующее окно.
    #[test]
    fn too_many_layers() {
        let s = Settings {
            mode: Mode::Effects(Effect::Snow),
            density: 2,
            span: false,
            pause_battery: false,
        };
        let faces = [
            face(1, (0..10).map(|n| layer(n, 0.5)).collect()),
            face(2, vec![layer(3, 0.25)]),
            face(3, (0..30).map(|n| layer(n % 4, 1.0)).collect()),
            face(4, vec![]),
        ];
        let b = encode(&s, &faces);
        let out = decode(&b[4..]).expect("сообщение с лишними картинками читается");
        check_limits(&b[4..], &out);
        let want = [
            face(1, (0..8).map(|n| layer(n, 0.5)).collect()),
            face(2, vec![layer(3, 0.25)]),
            face(3, (0..8).map(|n| layer(n % 4, 1.0)).collect()),
            face(4, vec![]),
        ];
        assert!(same_faces(&out.1, &want), "первые восемь картинок и все окна после них — на месте");
        // ровно восемь — ничего не теряется
        let exact = [face(1, (0..8).map(|n| layer(n, 0.5)).collect()), face(2, vec![])];
        assert!(same_faces(&round_trip(&s, &exact).1, &exact));
    }

    // непрозрачность «не число» и бесконечность приводятся к допустимому — от 0 до 1
    #[test]
    fn opacity_is_always_a_number_from_0_to_1() {
        assert_eq!(sane_opacity(0.5), 0.5);
        assert_eq!((sane_opacity(0.0), sane_opacity(1.0)), (0.0, 1.0));
        assert_eq!((sane_opacity(-0.1), sane_opacity(1.1)), (0.0, 1.0));
        assert_eq!((sane_opacity(f32::NEG_INFINITY), sane_opacity(f32::INFINITY)), (0.0, 1.0));
        assert_eq!((sane_opacity(f32::NAN), sane_opacity(-f32::NAN)), (1.0, 1.0));
        let s = video("C:\\v.mp4");
        let weird = [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::from_bits(0x7FA0_0001)];
        let faces = [face(1, weird.iter().map(|&o| layer(2, o)).collect())];
        let back = round_trip(&s, &faces).1;
        let got: Vec<f32> = back[0].layers.iter().map(|l| l.opacity).collect();
        assert_eq!(got, [1.0, 1.0, 1.0, 0.0, 1.0]);
        check_limits(&encode(&s, &faces)[4..], &(s, back));
    }

    /// Канал, из которого приходит только то, что в нём лежит, а потом он «закрывается».
    fn pipe(bytes: &[u8]) -> std::io::Cursor<Vec<u8>> {
        std::io::Cursor::new(bytes.to_vec())
    }

    // чтение из канала: сообщения подряд читаются по одному и разбираются
    #[test]
    fn messages_are_read_from_the_pipe_one_by_one() {
        let faces = vec![face(0x1234, vec![layer(500, 0.5), layer(3, 1.0)])];
        let first = encode(&video("C:\\Видео\\море.mp4"), &faces);
        let second = encode(&video("D:\\v.webm"), &[]);
        let mut inp = pipe(&[&first[..], &second[..]].concat());
        let mut buf = Vec::new();
        assert!(read_message(&mut inp, &mut buf));
        assert_eq!(buf, first[4..]);
        assert!(same_faces(&decode(&buf).unwrap().1, &faces));
        assert!(read_message(&mut inp, &mut buf));
        assert_eq!(buf, second[4..], "в буфере только новое сообщение");
        assert!(decode(&buf).unwrap().0 == video("D:\\v.webm"));
        // канал закрылся
        assert!(!read_message(&mut inp, &mut buf));
        assert!(buf.is_empty());
        // пустое сообщение (длина 0) читается, а вот разобрать его нельзя
        assert!(read_message(&mut pipe(&[0, 0, 0, 0]), &mut buf));
        assert!(buf.is_empty() && decode(&buf).is_none());
    }

    // оборванный канал: неполная длина и неполное сообщение — не сообщение
    #[test]
    fn broken_pipe_is_not_a_message() {
        let full = encode(&video("C:\\v.mp4"), &[face(1, vec![layer(40, 0.5)])]);
        let mut buf = Vec::new();
        for n in 0..full.len() {
            assert!(!read_message(&mut pipe(&full[..n]), &mut buf), "первые {n} байт из {}", full.len());
        }
        assert!(read_message(&mut pipe(&full), &mut buf));
    }

    // Длине из первых 4 байт верить нельзя: под обещанные, но не пришедшие мегабайты память не берётся,
    // а длина больше предела отвергается сразу, без чтения.
    #[test]
    fn promised_length_does_not_allocate() {
        // обещано самое большое разрешённое сообщение, а пришло 10 байт
        let mut bytes = (MAX_MESSAGE as u32).to_le_bytes().to_vec();
        bytes.extend_from_slice(&[7; 10]);
        let mut buf = Vec::new();
        assert!(!read_message(&mut pipe(&bytes), &mut buf));
        assert!(buf.capacity() < 64 * 1024, "буфер вырос до {} байт", buf.capacity());
        // длина больше предела: дальше 4 байт длины из канала ничего не читается
        for len in [MAX_MESSAGE as u32 + 1, 256 << 20, u32::MAX] {
            let mut bytes = len.to_le_bytes().to_vec();
            bytes.extend_from_slice(&[7; 100]);
            let mut inp = pipe(&bytes);
            let mut buf = Vec::new();
            assert!(!read_message(&mut inp, &mut buf), "длина {len}");
            assert_eq!((inp.position(), buf.capacity()), (4, 0), "длина {len}");
        }
    }

    // предел посчитан от настоящих размеров: в него помещаются два монитора 4K, целиком закрытых
    // часами и погодой, а настоящее сообщение (полоска часов и небольшой виджет) намного меньше
    #[test]
    fn message_limit_fits_real_messages() {
        let full_4k = 3840 * 2160 * 4;
        assert!(MAX_MESSAGE >= 2 * 2 * full_4k);
        // и при этом он меньше прежних 256 МБ (числа постоянные — проверяются уже при сборке)
        const { assert!(MAX_MESSAGE < 256 << 20) };
        // часы 2400×900 и погода 700×350 на мониторе 4K
        let usual = encode(
            &video("C:\\Видео\\море.mp4"),
            &[face(1, vec![layer(2400 * 900, 1.0), layer(700 * 350, 1.0)])],
        );
        assert!(usual.len() < MAX_MESSAGE / 10, "обычное сообщение: {} байт", usual.len());
        let mut buf = Vec::new();
        assert!(read_message(&mut pipe(&usual), &mut buf));
        assert_eq!(decode(&buf).map(|(_, f)| f[0].layers[0].px.len()), Some(2400 * 900));
    }

    // Отправитель сверяет длину с тем же пределом, что и получатель: ровно предел — ещё можно,
    // на байт больше — уже нет (такое сообщение процесс отверг бы и закрылся).
    #[test]
    fn sender_checks_the_same_limit_as_reader() {
        assert!(payload_fits(0));
        assert!(payload_fits(MAX_MESSAGE));
        assert!(!payload_fits(MAX_MESSAGE + 1));
        assert!(!payload_fits(usize::MAX));
        // длина в сообщении — без первых 4 байт; обычное сообщение проходит с большим запасом
        let usual = encode(&video("C:\\Видео\\море.mp4"), &[face(1, vec![layer(2400 * 900, 1.0)])]);
        assert!(fits(&usual));
        // то, что отправитель считает годным, получатель действительно читает
        let mut buf = Vec::new();
        assert!(read_message(&mut pipe(&usual), &mut buf));
        // пустое и обрезанное «сообщение» короче 4 байт не роняет проверку
        assert!(fits(&[]) && fits(&[1, 2]));
    }

    // неизвестные номера режима и эффекта (новая версия главной программы) — «выключено» и «без эффекта»
    #[test]
    fn unknown_codes() {
        let mut b = encode(
            &Settings {
                mode: Mode::Effects(Effect::Rain),
                density: 2,
                span: false,
                pause_battery: false,
            },
            &[],
        );
        b[4] = 9;
        assert!(decode(&b[4..]).unwrap().0.mode == Mode::Off);
        b[4] = 1;
        b[5] = 200;
        assert!(decode(&b[4..]).unwrap().0.mode == Mode::Effects(Effect::None));
    }

    // оборванное сообщение: любой его кусок с начала — это None, а не паника и не «половина настроек»
    #[test]
    fn every_prefix_is_rejected() {
        let faces = vec![
            face(0x1234, vec![layer(5, 0.5), layer(2, 1.0)]),
            face(2, vec![]),
            face(3, vec![layer(9, 0.1)]),
        ];
        let full = encode(&video("C:\\Видео\\море.mp4"), &faces);
        let body = &full[4..];
        assert!(decode(body).is_some());
        for n in 0..body.len() {
            assert!(
                decode(&body[..n]).is_none(),
                "первые {n} байт из {} не должны разбираться",
                body.len()
            );
        }
        // лишние байты в конце не мешают
        let mut longer = body.to_vec();
        longer.extend_from_slice(&[0xAB; 7]);
        assert!(same_faces(&decode(&longer).unwrap().1, &faces));
    }

    // длины из сообщения огромные, а данных нет: разбор отказывается сразу и память не просит
    #[test]
    fn huge_lengths_do_not_allocate() {
        // режим, эффект, плотность (4), два флага — и дальше длина пути
        let head = [2u8, 0, 2, 0, 0, 0, 0, 0];
        let with = |tail: &[u8]| [&head[..], tail].concat();
        assert!(decode(&with(&[0xFF; 4])).is_none(), "путь на 4 ГБ");
        // путь пустой, окон «4 миллиарда», данных нет
        assert!(decode(&with(&[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF])).is_none());
        // одно окно, картинок «4 миллиарда»
        let mut one_face = with(&[0, 0, 0, 0, 1, 0, 0, 0]);
        one_face.extend_from_slice(&[0; 24]); // номер окна и его место
        let mut many_layers = one_face.clone();
        many_layers.extend_from_slice(&[0xFF; 4]);
        assert!(decode(&many_layers).is_none());
        // одна картинка на «4 миллиарда» точек (16 ГБ)
        let mut big_layer = one_face.clone();
        big_layer.extend_from_slice(&[1, 0, 0, 0]);
        big_layer.extend_from_slice(&[0; 20]); // место картинки и непрозрачность
        big_layer.extend_from_slice(&[0xFF; 4]);
        big_layer.extend_from_slice(&[7; 64]);
        assert!(decode(&big_layer).is_none());
        // окон заявлено много, а данные есть только на заголовки: каждое окно без картинок — 28 байт
        let mut empty_faces = with(&[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        empty_faces.extend_from_slice(&[0; 28 * 16]);
        let out = decode(&empty_faces).expect("16 пустых окон разбираются");
        assert_eq!(out.1.len(), 16);
        check_limits(&empty_faces, &out);
    }

    #[test]
    fn bad_path_is_rejected() {
        // путь — не UTF-8
        let mut b = vec![2u8, 0, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0xFF, 0xFE];
        b.extend_from_slice(&[0; 4]);
        assert!(decode(&b).is_none());
    }

    // мусор: случайные байты разной длины — без паники, с соблюдением ограничений
    #[test]
    fn random_bytes_do_not_panic() {
        let mut rng = Xor(0x2545_F491_4F6C_DD1D);
        let mut parsed = 0;
        for i in 0..20_000 {
            let len = rng.below(if i % 50 == 0 { 4096 } else { 96 });
            let mut b = rng.bytes(len);
            // половину попыток делаем «похожими на правду»: путь пустой, окон немного — так разбор заходит глубже
            if i % 2 == 0 && b.len() >= 16 {
                b[8..12].copy_from_slice(&0u32.to_le_bytes());
                b[12..16].copy_from_slice(&(rng.below(3) as u32).to_le_bytes());
            }
            if let Some(out) = decode(&b) {
                check_limits(&b, &out);
                parsed += 1;
            }
        }
        assert!(
            parsed > 0,
            "хотя бы часть «похожих на правду» сообщений должна разобраться — иначе тест ничего не проверяет"
        );
    }

    // порча правильного сообщения: меняем случайные байты (в том числе длины) и обрываем
    #[test]
    fn damaged_messages_do_not_panic() {
        let mut rng = Xor(0x9E37_79B9_7F4A_7C15);
        let faces = vec![face(0x1234, vec![layer(40, 0.5), layer(3, 1.0)]), face(2, vec![layer(17, 0.3)])];
        let full = encode(&video("C:\\Видео\\море.mp4"), &faces);
        let body = &full[4..];
        for _ in 0..20_000 {
            let mut b = body.to_vec();
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(b.len());
                b[at] = match rng.below(4) {
                    0 => 0xFF,
                    1 => 0,
                    _ => rng.next() as u8,
                };
            }
            if rng.below(3) == 0 {
                b.truncate(rng.below(b.len() + 1));
            }
            if let Some(out) = decode(&b) {
                check_limits(&b, &out);
            }
        }
    }

    #[test]
    fn notes_parsed() {
        assert_eq!(parse_note("SURF 123 456\n"), Some(Note::Surface(123, 456)));
        assert_eq!(parse_note("DROP 5\n"), Some(Note::Drop(5)));
        // пробелы, табуляция и конец строки Windows не мешают
        assert_eq!(parse_note("  SURF\t12   34\r\n"), Some(Note::Surface(12, 34)));
        // номера окон бывают «отрицательными» (старший бит) и большими
        assert_eq!(parse_note("SURF -5 7"), Some(Note::Surface(-5, 7)));
        assert_eq!(parse_note("DROP 140737488355327"), Some(Note::Drop(0x7FFF_FFFF_FFFF)));
        // у DROP лишнее в хвосте не важно
        assert_eq!(parse_note("DROP 5 лишнее"), Some(Note::Drop(5)));
        assert_eq!(parse_note("SURF 1 2 3"), Some(Note::Surface(1, 2)));
    }

    #[test]
    fn broken_notes_are_skipped() {
        for line in [
            "",
            "\n",
            "SURF",
            "SURF 1",
            "SURF x 2",
            "SURF 1 x",
            "DROP",
            "DROP x",
            "surf 1 2",
            "drop 1",
            "SURF1 2",
            "HELLO 1 2",
            "SURF 99999999999999999999999 1",
            "SURF 1.5 2",
            "SURF 0x10 2",
            "журнал: что-то случилось",
        ] {
            assert_eq!(parse_note(line), None, "строка «{line}»");
        }
    }

    // что процесс пишет, то главная программа и читает
    #[test]
    fn note_lines_round_trip() {
        assert_eq!(surf_line(66_000, 1_234), "SURF 66000 1234");
        assert_eq!(drop_line(66_000), "DROP 66000");
        for (f, k) in [(1isize, 2isize), (-1, isize::MAX), (isize::MIN, 0), (0x1234_5678, 0x7FFF_0000_0000)] {
            assert_eq!(parse_note(&format!("{}\n", surf_line(f, k))), Some(Note::Surface(f, k)));
            assert_eq!(parse_note(&format!("{}\n", drop_line(f))), Some(Note::Drop(f)));
        }
    }
}
