// Надёжная работа с файлом программы: прочитать «под замком» (пока замок держится, файл нельзя
// подменить) и поставить новый файл на место прежнего так, чтобы там никогда не оказался
// недописанный. Этим пользуются и обновление (update.rs), и установщик (setup.rs) — поэтому здесь,
// отдельно от обоих.
use crate::i18n::tr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Самый большой файл программы, с которым работаем (скачиваем, проверяем, ставим на место).
pub(crate) const EXE_LIMIT: u64 = 64 << 20;

/// Открыть файл «под замком»: пока он открыт, файл нельзя ни переписать, ни удалить, ни
/// переименовать (то есть подменить другим) — а читать и запускать можно.
pub(crate) fn lock_file(p: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(1).open(p) // 1 = FILE_SHARE_READ: другим — только чтение
}

/// Взять файл под замок и прочитать его целиком ЧЕРЕЗ этот замок. Дальше работаем с прочитанным:
/// что бы потом ни сделали с именем файла, на место программы ляжет именно это содержимое.
pub(crate) fn read_locked(p: &Path) -> std::io::Result<(File, Vec<u8>)> {
    use std::io::Read;
    let lock = lock_file(p)?;
    let mut data = Vec::new();
    (&lock).take(EXE_LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > EXE_LIMIT {
        return Err(std::io::Error::other(tr("файл слишком большой")));
    }
    Ok((lock, data))
}

/// Сколько раз и с какой паузой пробовать: файл программы может быть ещё занят (она закрывается,
/// его смотрит антивирус).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Retry {
    pub tries: u32,
    pub pause: Duration,
}

/// Почему файл не встал на место. В обоих случаях прежний файл цел.
#[derive(Debug, PartialEq)]
pub(crate) enum PlaceError {
    /// Не записалась копия рядом (нет места, нет прав, мешает другая программа).
    Write(String),
    /// Копия записана, но поставить её на место не дали: прежний файл занят.
    Swap(String),
}

impl PlaceError {
    /// Что ответила Windows.
    pub(crate) fn detail(&self) -> &str {
        match self {
            PlaceError::Write(e) | PlaceError::Swap(e) => e,
        }
    }
}

impl std::fmt::Display for PlaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaceError::Write(e) => write!(f, "не записался новый файл рядом с программой: {e}"),
            PlaceError::Swap(e) => write!(f, "файл программы занят, заменить его не дали: {e}"),
        }
    }
}

/// Имя временной копии рядом с рабочим файлом: «Hora.exe» → «Hora.exe.new».
pub(crate) fn new_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(".new");
    PathBuf::from(s)
}

/// Записать data в файл new и дождаться, пока он действительно окажется на диске.
fn write_new(data: &[u8], new: &Path) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    if data.is_empty() {
        // пустой «exe» на место программы не ставим
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    // хвост от прошлой неудачи (выключили питание посреди записи) — убрать и писать заново
    match std::fs::remove_file(new) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // Только новый файл (create_new) и без доступа для других, пока пишем (share_mode 0).
    // Права доступа не задаём: файл получает их от папки — в Program Files это «менять может
    // только администратор», то же, что у самого Hora.exe.
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(new)?;
    f.write_all(data)?;
    // без этого после сбоя питания на месте программы мог бы оказаться файл с пустым содержимым
    f.sync_all()
}

/// Поставить готовый файл new на место target одним переименованием.
fn swap_in(new: &Path, target: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    let from = crate::util::wide_os(new.as_os_str());
    let to = crate::util::wide_os(target.as_os_str());
    // SAFETY: оба пути — наши строки UTF-16 с нулём на конце, они живут до конца вызова; Windows
    // их только читает. Итог узнаём по возвращённому числу, код ошибки берём сразу после вызова.
    let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Поставить data на место target так, чтобы там никогда не оказался недописанный файл: целиком
/// записать рядом («Hora.exe.new»), сбросить на диск и одним переименованием заменить прежний.
/// Переименование внутри одной папки диск делает «всё или ничего»: что бы ни случилось (питание,
/// нехватка места, антивирус), на месте остаётся либо прежний файл, либо новый целиком.
/// Не вышло — прежний файл не тронут, временная копия убрана.
///
/// Пишется только содержимое: метка «скачано из интернета» (поток Zone.Identifier) у нового файла
/// не появляется, а старый файл со всеми его метками уходит целиком.
pub(crate) fn put_in_place(data: &[u8], target: &Path, retry: Retry) -> Result<(), PlaceError> {
    let new = new_path(target);
    let mut written = false;
    let mut last = PlaceError::Write(String::new());
    for attempt in 0..retry.tries.max(1) {
        if attempt > 0 {
            std::thread::sleep(retry.pause);
        }
        if !written {
            if let Err(e) = write_new(data, &new) {
                last = PlaceError::Write(e.to_string());
                continue;
            }
            written = true;
        }
        // прежний файл может быть ещё занят закрывающейся программой — тогда пробуем снова
        match swap_in(&new, target) {
            Ok(()) => return Ok(()),
            Err(e) => last = PlaceError::Swap(e.to_string()),
        }
    }
    let _ = std::fs::remove_file(&new);
    Err(last)
}

// Тесты лежат отдельно — в src/files/tests.rs.
#[cfg(test)]
mod tests;
