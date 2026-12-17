// Процесс живых обоев: Hora.exe --live.
// Живые обои рисует вторая копия программы. Главная программа передаёт ей настройки и картинки часов
// через канал (стандартный ввод). Живые обои выключили — процесс закрывается, и вся память видеокарты
// и видеопроигрывателя возвращается системе. Главная программа закрылась или упала — канал оборвался,
// и процесс живых обоев завершается сам.
use super::proto::{decode, read_message};
use super::render::{Gpu, Renderer};
use super::{Face, Mode, Settings};
use crate::util::log;
use std::sync::{Arc, Mutex};
use windows::Win32::System::Com::*;

/// Что показывать: последнее, что прислала главная программа (читает поток-читатель, рисует run).
struct Shared {
    settings: Settings,
    faces: Vec<Face>,
    ver: u64, // растёт при каждом обновлении — поток узнаёт, что пора перечитать
    stop: bool,
}

/// Главная программа (процесс), которой передаём ключи поверхностей.
pub(super) static PARENT: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

/// Строка новостей для главной программы.
pub(super) fn tell(line: &str) {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    let _ = o.write_all(line.as_bytes());
    let _ = o.write_all(b"\n");
    let _ = o.flush();
}

/// Точка входа процесса живых обоев (Hora.exe --live <номер процесса главной программы>).
pub fn child_main(parent_pid: u32) {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE};
    // SAFETY: только число (номер процесса); если такого процесса нет, вернётся пусто — это проверяем.
    // Полученный ключ процесса держим до конца работы (он нужен для передачи ключей поверхностей).
    let h = unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, parent_pid) };
    if h.is_null() {
        log("живые обои: нет связи с главной программой");
        return;
    }
    let _ = PARENT.set(h as isize);
    let shared = Arc::new(Mutex::new(Shared {
        settings: Settings {
            mode: Mode::Off,
            density: 2,
            span: false,
            pause_battery: true,
        },
        faces: Vec::new(),
        ver: 0,
        stop: false,
    }));
    // читатель: сообщения из канала → общие настройки; канал оборвался — главная программа закрылась
    let sh = shared.clone();
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let mut inp = std::io::stdin().lock();
        loop {
            // буфер свой у каждого сообщения: после разбора он освобождается и память не держит
            let mut buf = Vec::new();
            if !read_message(&mut inp, &mut buf) {
                break; // канал закрыт или это не наше сообщение (см. proto::read_message)
            }
            let Some((s, f)) = decode(&buf) else { break };
            if let Ok(mut g) = sh.lock() {
                g.settings = s;
                g.faces = f;
                g.ver += 1;
            }
        }
        if let Ok(mut g) = sh.lock() {
            g.stop = true;
            g.ver += 1;
        }
        // цикл рисования мог зависнуть в драйвере — не оставляем процесс висеть без главной программы
        std::thread::sleep(std::time::Duration::from_secs(5));
        std::process::exit(0);
    });
    run(&shared);
}

// ---------------- цикл рисования ----------------

fn run(shared: &Arc<Mutex<Shared>>) {
    // SAFETY: включаем COM для этого потока; парный CoUninitialize — в конце функции, в этом же потоке,
    // после того как все объекты COM (внутри r) отпущены через r.reset()
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut r = Renderer::asleep();
    let mut seen = u64::MAX;
    let mut gpu_fail = 0u32;
    let mut errors = 0u32; // ошибок вывода подряд
    loop {
        // свежие настройки
        let (settings, faces, ver, stop) = match shared.lock() {
            Ok(s) => (s.settings.clone(), s.faces.clone(), s.ver, s.stop),
            Err(_) => break,
        };
        if stop {
            break;
        }
        if ver != seen {
            r.rects = faces.iter().map(|f| (f.hwnd, f.rect)).collect();
        }
        // «глубокий сон»: видеокарта отпущена, только следим, не открылся ли рабочий стол
        if r.dormant {
            seen = ver;
            let _ = r.frame(&settings);
            if !r.all_paused {
                r.dormant = false;
                seen = u64::MAX; // проснулись — всё собрать заново (видео продолжит с того же места)
                log("живые обои: рабочий стол снова виден — продолжаю");
            } else {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            continue;
        }
        if r.gpu.is_none() {
            match Gpu::new() {
                Ok(g) => {
                    r.gpu = Some(g);
                    gpu_fail = 0;
                    seen = u64::MAX; // всё пересоздать на новом устройстве
                }
                Err(e) => {
                    gpu_fail += 1;
                    if gpu_fail == 1 {
                        log(&format!("живые обои: видеокарта недоступна ({e}) — пробую снова"));
                    }
                    std::thread::sleep(std::time::Duration::from_secs(if gpu_fail < 5 { 2 } else { 15 }));
                    continue;
                }
            }
        }
        if ver != seen {
            seen = ver;
            if let Err(e) = r.apply(&settings, &faces) {
                log(&format!("живые обои: не удалось подготовить вывод: {e}"));
                r.reset();
                std::thread::sleep(std::time::Duration::from_secs(2));
                continue;
            }
        }
        match r.frame(&settings) {
            Ok(true) => {
                errors = 0;
                wait_vsync();
            }
            Ok(false) => std::thread::sleep(std::time::Duration::from_millis(250)), // пауза: рабочего стола не видно
            Err(e) => {
                // устройство потеряно (обновили драйвер, сменилась видеокарта) — собираем всё заново,
                // но если ошибка повторяется, ждём всё дольше (не мигаем и не забиваем журнал)
                errors += 1;
                let wait = retry_wait_secs(errors);
                if errors <= 3 || errors.is_multiple_of(10) {
                    log(&format!("живые обои: ошибка вывода ({e}) — пересоздаю через {wait} с"));
                }
                r.reset();
                seen = u64::MAX;
                std::thread::sleep(std::time::Duration::from_secs(wait.min(60)));
            }
        }
    }
    r.reset();
    // SAFETY: парный к CoInitializeEx в начале; объекты COM уже отпущены
    unsafe { CoUninitialize() };
}

/// Ждёт следующего обновления экрана (кадры в такт монитору).
fn wait_vsync() {
    let t = std::time::Instant::now();
    // SAFETY: функция без параметров
    let hr = unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() };
    // не вышло или вернулась сразу (экран выключен) — ждём сами, чтобы не крутить цикл вхолостую
    if hr != 0 || t.elapsed() < std::time::Duration::from_millis(2) {
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}

/// Сколько секунд ждать перед пересозданием вывода после `errors` ошибок подряд: 1, 2, 4, 8, 16, 32 и дальше 32.
fn retry_wait_secs(errors: u32) -> u64 {
    1u64 << errors.min(6).saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    // пауза перед повтором удваивается и останавливается на 32 секундах
    #[test]
    fn retry_wait_grows_and_stops() {
        let waits: Vec<u64> = (1..=8).map(retry_wait_secs).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 32, 32]);
        // крайние значения: «ноль ошибок» и очень много — без переполнения сдвига
        assert_eq!(retry_wait_secs(0), 1);
        assert_eq!(retry_wait_secs(u32::MAX), 32);
    }
}
