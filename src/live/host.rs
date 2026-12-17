// Управление процессом живых обоев из главной программы: запуск и остановка, отправка настроек,
// приём новостей и показ присланных поверхностей слоем поверх окон часов.
use super::proto::{encode, fits, parse_note, Note};
use super::{Face, Mode, Settings, WM_LIVE};
use crate::util::log;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::DirectComposition::*;

/// Слой поверх окна часов (в главной программе).
struct Shown {
    face: isize,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual2,
    handle: Option<HANDLE>,
}

/// Что с процессом живых обоев — для окна настроек.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Health {
    /// Процесс работает.
    Running,
    /// Процесса сейчас нет: он не нужен или будет запущен при следующей перерисовке часов.
    Waiting,
    /// Запустить не удалось — или процесс несколько раз подряд закрылся сразу после запуска.
    Failed,
}

/// `running` — процесс жив; `gave_up` — после нескольких падений подряд его больше не запускаем;
/// `start_failed` — последняя попытка запуска не удалась.
fn health_of(running: bool, gave_up: bool, start_failed: bool) -> Health {
    if running {
        Health::Running
    } else if gave_up || start_failed {
        Health::Failed
    } else {
        Health::Waiting
    }
}

/// Управление процессом живых обоев (из главной программы).
pub struct Live {
    notify: isize, // окно главной программы: ему приходит WM_LIVE, когда есть новости от процесса
    child: Option<std::process::Child>,
    tx: Option<std::sync::mpsc::Sender<Vec<u8>>>,
    notes: Arc<Mutex<Vec<(u64, Note)>>>, // (номер запуска процесса, новость)
    dcomp: Option<IDCompositionDesktopDevice>,
    shown: Vec<Shown>,
    gen: u64,                            // номер текущего запуска процесса
    started: Option<std::time::Instant>, // когда запустили текущий процесс
    fails: u32,                          // сколько раз подряд процесс закрылся вскоре после запуска
    gave_up: bool,                       // закрывался слишком часто — не перезапускаем до смены режима
    start_failed: bool,                  // последняя попытка запустить процесс не удалась
    too_big_logged: bool,                // о слишком большом сообщении уже написали в журнал
    faces: Vec<isize>,                   // наши окна часов: слои от процесса принимаем только для них
}

impl Live {
    pub fn new(notify: isize) -> Self {
        Live {
            notify,
            child: None,
            tx: None,
            notes: Arc::new(Mutex::new(Vec::new())),
            dcomp: None,
            shown: Vec::new(),
            gen: 0,
            started: None,
            fails: 0,
            gave_up: false,
            start_failed: false,
            too_big_logged: false,
            faces: Vec::new(),
        }
    }

    /// Разобрать новости процесса: показать новые поверхности поверх окон часов, убрать ненужные.
    /// Возвращает true, если текущий процесс закрылся (тогда его стоит запустить заново).
    pub fn pump(&mut self) -> bool {
        let notes: Vec<(u64, Note)> = match self.notes.lock() {
            Ok(mut n) => std::mem::take(&mut *n),
            Err(_) => return false,
        };
        let mut exited = false;
        for (gen, n) in notes {
            if gen != self.gen {
                // новость от прошлого процесса: его слои уже убраны, ключ просто закрываем
                if let Note::Surface(_, h) = n {
                    close_key(HANDLE(h as *mut _));
                }
                continue;
            }
            match n {
                Note::Surface(face, h) if !self.faces.contains(&face) => {
                    // окно не наше — слой не кладём, ключ (он уже в нашем процессе) закрываем
                    close_key(HANDLE(h as *mut _));
                }
                Note::Surface(face, h) => {
                    if let Err(e) = self.show(face, HANDLE(h as *mut _)) {
                        log(&format!("живые обои: не удалось показать слой: {e}"));
                        close_key(HANDLE(h as *mut _));
                    }
                }
                Note::Drop(face) => self.hide(face),
                Note::Exit => {
                    self.clear();
                    exited = true;
                }
            }
        }
        exited
    }

    fn show(&mut self, face: isize, h: HANDLE) -> windows::core::Result<()> {
        // SAFETY: вызовы DirectComposition через проверенные обёртки COM (объекты живы, пока живы переменные).
        // face — наше окно часов (pump пропускает сюда только окна из self.faces); h — ключ поверхности,
        // уже продублированный в наш процесс. Прежний ключ слоя закрываем ровно один раз — когда заменили его новым.
        unsafe {
            if self.dcomp.is_none() {
                // композиция без видеокарты: только раскладка слоёв, рисует другой процесс
                self.dcomp = Some(DCompositionCreateDevice2(None)?);
            }
            let dc = self.dcomp.as_ref().ok_or_else(windows::core::Error::empty)?;
            if !self.shown.iter().any(|s| s.face == face) {
                let target = dc.CreateTargetForHwnd(HWND(face as *mut _), true)?;
                let visual = dc.CreateVisual()?;
                target.SetRoot(&visual)?;
                self.shown.push(Shown {
                    face,
                    _target: target,
                    visual,
                    handle: None,
                });
            }
            let surface = dc.CreateSurfaceFromHandle(h)?;
            let s = self
                .shown
                .iter_mut()
                .find(|s| s.face == face)
                .ok_or_else(windows::core::Error::empty)?;
            s.visual.SetContent(&surface)?;
            if let Some(old) = s.handle.replace(h) {
                let _ = windows::Win32::Foundation::CloseHandle(old);
            }
            // с этого места ключ принадлежит слою (закроется в hide) — ошибку Commit только записываем
            if let Err(e) = dc.Commit() {
                log(&format!("живые обои: композиция не обновилась: {e}"));
            }
        }
        Ok(())
    }

    fn hide(&mut self, face: isize) {
        if let Some(i) = self.shown.iter().position(|s| s.face == face) {
            let s = self.shown.remove(i);
            // SAFETY: слой наш; его ключ поверхности закрываем один раз — запись о слое уже вынута из списка
            unsafe {
                let _ = s.visual.SetContent(None);
                if let Some(h) = s.handle {
                    let _ = windows::Win32::Foundation::CloseHandle(h);
                }
            }
            drop(s);
            if let Some(dc) = &self.dcomp {
                // SAFETY: обычный вызов COM у живого объекта
                unsafe {
                    let _ = dc.Commit();
                }
            }
        }
        if self.shown.is_empty() {
            self.dcomp = None;
        }
    }

    /// Убрать все слои (процесс закрылся или режим выключен).
    fn clear(&mut self) {
        let faces: Vec<isize> = self.shown.iter().map(|s| s.face).collect();
        for f in faces {
            self.hide(f);
        }
        self.dcomp = None;
    }

    /// Передать настройки и окна. Процесс запускается, когда есть что показывать, и закрывается,
    /// когда режим выключен.
    pub fn update(&mut self, settings: Settings, faces: Vec<Face>) {
        if settings.mode == Mode::Off || faces.is_empty() {
            self.stop();
            return;
        }
        self.faces = faces.iter().map(|f| f.hwnd).collect();
        // окна часов пересоздали — со старых окон слои убираем
        let gone: Vec<isize> = self
            .shown
            .iter()
            .map(|s| s.face)
            .filter(|f| !faces.iter().any(|x| x.hwnd == *f))
            .collect();
        for f in gone {
            self.hide(f);
        }
        if !self.running() {
            self.spawn();
        }
        if let Some(tx) = &self.tx {
            let message = encode(&settings, &faces);
            if !fits(&message) {
                // Такое сообщение процесс не примет: сочтёт канал испорченным и закроется, мы запустим
                // его заново и пришлём то же самое — и так по кругу. Поэтому не отправляем вовсе:
                // у процесса остаются прежние настройки и картинки. В журнал пишем один раз, а не на каждом тике.
                if !self.too_big_logged {
                    self.too_big_logged = true;
                    log(&format!(
                        "живые обои: сообщение слишком большое ({} МБ) — не отправлено, у процесса остаются прежние настройки",
                        message.len() >> 20
                    ));
                }
            } else {
                self.too_big_logged = false;
                if tx.send(message).is_err() {
                    self.tx = None;
                }
            }
        }
    }

    /// Закрыть процесс живых обоев: обрываем канал, он сам убирает слои и выходит.
    pub fn stop(&mut self) {
        self.tx = None;
        self.clear();
        if let Some(mut c) = self.child.take() {
            // ждём в стороне, чтобы не держать главную программу; не вышел за 3 с — закрываем силой
            let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(move || {
                for _ in 0..30 {
                    if !matches!(c.try_wait(), Ok(None)) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let _ = c.kill();
                let _ = c.wait();
            });
        }
        self.gave_up = false;
        self.start_failed = false;
        self.too_big_logged = false;
        self.fails = 0;
        self.started = None;
    }

    /// Что с процессом: работает, ждёт запуска или запустить его не удалось.
    pub fn health(&mut self) -> Health {
        let running = self.running();
        health_of(running, self.gave_up, self.start_failed)
    }

    /// Процесс живых обоев работает.
    pub fn running(&mut self) -> bool {
        match &mut self.child {
            Some(c) => matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn spawn(&mut self) {
        if self.gave_up {
            return;
        }
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
            // прошлый процесс прожил меньше 5 минут — это падение; три подряд — больше не пробуем
            let short = self
                .started
                .map(|t| t.elapsed() < std::time::Duration::from_secs(300))
                .unwrap_or(false);
            self.fails = if short { self.fails + 1 } else { 0 };
            if self.fails >= 3 {
                self.gave_up = true;
                log("живые обои: процесс несколько раз подряд закрылся с ошибкой — не перезапускаю, пока режим не переключат (подробности выше в журнале)");
                return;
            }
        }
        self.tx = None;
        self.gen += 1;
        self.started = Some(std::time::Instant::now());
        // пока процесс не запущен и не подключён — считаем попытку неудачной (ниже есть ранние выходы)
        self.start_failed = true;
        let Ok(exe) = std::env::current_exe() else {
            log("живые обои: не удалось узнать путь к программе — процесс не запущен");
            return;
        };
        use std::os::windows::process::CommandExt;
        let child = std::process::Command::new(exe)
            .arg("--live")
            .arg(std::process::id().to_string()) // чтобы процесс мог передать нам ключи поверхностей
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                log(&format!("живые обои: не удалось запустить процесс: {e}"));
                return;
            }
        };
        let Some(stdin) = child.stdin.take() else { return };
        // читатель: новости процесса (строки SURF/DROP) → очередь, и будим главное окно
        if let Some(out) = child.stdout.take() {
            let (notes, hwnd, gen) = (self.notes.clone(), self.notify, self.gen);
            let _ = std::thread::Builder::new()
                .stack_size(64 * 1024)
                .spawn(move || read_notes(out, notes, hwnd, gen));
        }
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        // писатель: отправляет только самое свежее сообщение (промежуточные устарели)
        let ok = std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || write_latest(rx, stdin))
            .is_ok();
        if !ok {
            log("живые обои: не удалось запустить поток отправки — процесс остановлен");
            let _ = child.kill();
            return;
        }
        self.child = Some(child);
        self.tx = Some(tx);
        self.start_failed = false;
    }
}

/// Закрывает присланный ключ поверхности, который так и не стал слоем.
fn close_key(h: HANDLE) {
    // SAFETY: ключ продублирован в наш процесс процессом живых обоев (это наша же программа, её номерам
    // доверяем) и больше нигде не записан — закрываем его ровно один раз
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(h);
    }
}

/// Читатель: новости процесса (строки SURF/DROP) → очередь, и будим главное окно.
/// Канал закрылся (процесс вышел) — последней кладём новость Exit.
fn read_notes(out: std::process::ChildStdout, notes: Arc<Mutex<Vec<(u64, Note)>>>, hwnd: isize, gen: u64) {
    use std::io::{BufRead, Read};
    let push = |n: Note| {
        if let Ok(mut q) = notes.lock() {
            q.push((gen, n));
        }
        // SAFETY: в сообщении нет указателей; закрытое окно PostMessageW просто не примет
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd as _, WM_LIVE, 0, 0);
        }
    };
    let mut rd = std::io::BufReader::new(out);
    loop {
        // строка новостей короткая; длиннее 256 байт — что-то не так, дальше не читаем
        let mut line = String::new();
        match (&mut rd).take(256).read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if !line.ends_with('\n') => break,
            Ok(_) => {}
        }
        if let Some(n) = parse_note(&line) {
            push(n);
        }
    }
    push(Note::Exit);
}

/// Писатель: отправляет процессу только самое свежее сообщение (промежуточные устарели).
fn write_latest(rx: std::sync::mpsc::Receiver<Vec<u8>>, mut stdin: std::process::ChildStdin) {
    use std::io::Write;
    while let Ok(mut m) = rx.recv() {
        while let Ok(n) = rx.try_recv() {
            m = n;
        }
        if stdin.write_all(&m).and_then(|_| stdin.flush()).is_err() {
            break; // процесс закрылся
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{health_of, Health};

    // Раньше окно настроек знало только «работает / не работает» и при любой неудаче запуска вечно
    // показывало «Запускаются…».
    #[test]
    fn failed_start_is_told_apart_from_waiting() {
        // работает — что бы ни было раньше
        assert_eq!(health_of(true, false, false), Health::Running);
        assert_eq!(health_of(true, false, true), Health::Running);
        // процесса нет, неудач не было: его запустит ближайшая перерисовка часов
        assert_eq!(health_of(false, false, false), Health::Waiting);
        // процесс не запустился
        assert_eq!(health_of(false, false, true), Health::Failed);
        // три раза подряд закрылся сразу после запуска — больше не запускаем
        assert_eq!(health_of(false, true, false), Health::Failed);
        assert_eq!(health_of(false, true, true), Health::Failed);
    }
}
