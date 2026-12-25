# Changelog · Журнал изменений

Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions follow [SemVer](https://semver.org/).

## [Unreleased]

## [1.0.0] — 2026-12-26
### Security · Безопасность
- The downloaded update is verified "under lock" (the file cannot be overwritten, deleted or renamed) and the lock is held until Windows starts it — including the administrator prompt of an "all users" install. Before, another program of the same user could swap the file between the signature check and the launch. · Скачанное обновление проверяется «под замком» и остаётся под ним до запуска, в том числе до запроса прав администратора.
- The signature is now tied to the version: the file must contain exactly the announced version, and an "all users" install is never replaced by an older one. A genuine but old signed installer is no longer accepted as an update (rollback). · Подпись привязана к номеру версии: старый подписанный установщик за обновление не принимается.
- A process running as administrator ignores the `HORA_DEBUG_LOG` variable and no longer takes the System32 path from `SystemRoot` — both are set by the ordinary user. · Процесс с правами администратора не слушает `HORA_DEBUG_LOG` и не берёт путь к System32 из `SystemRoot`.

### Added · Добавлено
- The settings window follows Windows accessibility settings: contrast themes (system colours and outlines), "Text size" (the whole window is enlarged), and "Animation effects" (off — transitions are instant). · Окно настроек учитывает контрастные темы, «Размер текста» и выключенные анимации Windows.
- Readable contrast in both themes: dark text on the orange button in the dark theme, more visible outlines of the city field, the scrollbar and slider tracks. The brand orange and blue are unchanged. · Контраст по норме в обеих темах: тёмный текст на оранжевой кнопке, заметнее рамки поля города, полоса прокрутки и дорожки ползунков.
- Clear messages where there was silence: an empty city search, a search with no network, a folder that cannot be opened. · Понятные сообщения там, где была тишина.
- The settings window works from the keyboard: Tab / Shift+Tab between controls, arrows inside a group (sections, option rows, the position grid, sliders), Enter or Space to press, Esc to close, Ctrl+Tab to switch sections, PgUp/PgDn to scroll. The focus ring appears only while the keyboard is used. Screen readers still get only the window title. · Окно настроек управляется с клавиатуры: Tab, стрелки, Enter/пробел, Esc, Ctrl+Tab, PgUp/PgDn; рамка фокуса видна только при работе с клавиатуры. Программы экранного доступа по-прежнему читают только заголовок окна.

### Fixed · Исправлено
- A portable copy no longer takes over autostart. Started from another folder, it used to rewrite an autostart entry that pointed to a missing file, so after a reboot that copy started instead of the installed Hora. The "Start with Windows" switch now shows only this copy's autostart. · Переносная копия больше не забирает себе автозапуск; переключатель «Запускать вместе с Windows» показывает автозапуск именно этой копии.
- Uninstalling an "all users" copy and answering "No" to the administrator prompt used to leave Hora half removed: autostart gone, settings and favourites erased, the program still installed and closed. Personal data is now touched only after the system part is removed, and a declined uninstall starts Hora again. · Отказ в правах администратора при удалении «для всех» оставлял программу наполовину удалённой (автозапуск снят, настройки стёрты). Теперь личное удаляется только после системной части.
- A silent "all users" install over a running Hora starts it again afterwards. · Тихая установка «для всех» поверх работающей Hora запускает её снова.
- A menu item or a settings button pressed while Hora was busy used to be dropped silently; now the command waits its turn (up to 2 seconds). · Пункт меню или кнопка настроек, нажатые, когда программа занята, больше не пропадают.
- Failures that used to be silent are shown: a file or folder that cannot be opened, autostart that Windows refused to change, live wallpapers that did not start, a manual update check that could not begin. · Показываются неудачи, о которых раньше программа молчала.
- With seconds on the clock the settings window was redrawn every second; now only when the minute changes. · Окно настроек при часах с секундами перерисовывалось каждую секунду — теперь раз в минуту.
- Updating and installing never leave a half-written `Hora.exe`: the new file is written next to the old one and swapped in with a single rename; if anything fails, the previous version stays. · Обновление и установка не оставят недописанный `Hora.exe`: новый файл пишется рядом и встаёт на место одним переименованием.
- System events are no longer lost while Hora is busy: a clock change, wake-up, Explorer restart or display change is remembered and handled a moment later. The tray icon no longer stays behind after exit. · События системы (перевод часов, пробуждение, перезапуск Explorer, смена экранов) больше не теряются, когда программа занята; значок не остаётся в трее после выхода.
- A wallpaper search that hangs no longer switches automatic change off until restart: after 10 minutes it is written off and the schedule goes on. · Зависший подбор обоев через 10 минут списывается, автосмена продолжается.
- Portrait monitors get portrait wallpapers (a 4x3 picture used to be requested). · Вертикальным мониторам подбираются вертикальные обои.
- Cache clean-up compared paths case-sensitively and could delete the current wallpaper. · Чистка кэша могла удалить текущие обои из-за регистра букв в пути.
- Fewer requests to Wallhaven: at most 8 searches per picture with a pause between them, and a 90-second rest after a "too many requests" answer. · Меньше запросов к Wallhaven, пауза после ответа «слишком много запросов».
- `config.ini`: a short colour (`#FFF`) reads as `#FFFFFF`, a colour of a wrong length is ignored, numbers out of range are moved to the nearest limit. · `config.ini`: короткий цвет `#FFF` читается правильно, числа вне пределов приводятся к ближайшей границе.
- The crash-report link is limited to 2000 bytes (a long Russian report used to produce a 9000-byte link), and the profile name is hidden whatever the letter case. · Ссылка отчёта о сбое не длиннее 2000 байт; имя профиля скрывается при любом регистре.
- The uninstall dialogs have their own title ("Uninstall Hora"). · У окон удаления свой заголовок.
- Automatic wallpaper change no longer stalls when the saved time of the last change is in the future (the PC clock was ahead, or the file was edited): the time is capped at "now". · Автосмена обоев больше не встаёт, если записанное время последней смены оказалось в будущем.
- Forecast weekdays come from the dates in the server reply (the city's time zone), not from the PC clock: for a far-away city the labels no longer shift by a day. · Дни недели в прогнозе считаются по датам из ответа сервера, а не по часам компьютера.
- A failed update now leaves its reason in the log (`wallclock.log`): the update helper used to run with the log switched off. · Причина неудачного обновления теперь остаётся в журнале.
- Uninstalling an "all users" copy from an already elevated process (UAC off, winget run as administrator) left the `Program Files\Hora` folder on disk. · При удалении «для всех», уже запущенном с правами администратора, папка программы оставалась на диске.
- Weather: `\n`, `\t` and other escapes in a city name turned into letters; a gap (`null`) in the forecast shifted the days by one; emoji written as `\uXXXX` pairs were lost. · Погода: управляющие знаки в названии города превращались в буквы, пропуск в прогнозе сдвигал дни, эмодзи терялись.
- Settings → Wallpaper with different wallpapers per monitor: the ♥ button on the first monitor's thumbnail did nothing (its number collided with a slider). · Кнопка «♥» у миниатюры первого монитора не срабатывала.
- The crash report no longer leaks the user name when the profile path is written with doubled backslashes. · В отчёт о сбое больше не попадает имя пользователя из пути с удвоенными слэшами.
- A junk port in an address is an error instead of silently becoming 443; the HTTP status of a reply is checked for read errors. · Мусорный порт в адресе — ошибка, а не молчаливый 443; код ответа сервера проверяется.
- A failed registry write during install is reported instead of ignored. · Ошибка записи в реестр при установке больше не проглатывается.

### Changed · Изменено
- Code layout: no two modules refer to each other any more. The program state tells the settings window about changes, and the settings window asks for commands, through messages to the main window; autostart and safe file replacement got modules of their own. Ten separate "busy, try again" timers became one. · Устройство кода: модули больше не ссылаются друг на друга по кругу; десять таймеров повтора сведены в один.
- The log is rotated instead of deleted: at 200 KB `wallclock.log` becomes `wallclock.log.1`. · Журнал не удаляется при 200 КБ, а уходит в архив `wallclock.log.1`.
- Built with `windows` / `windows-sys` 0.101 (was 0.58 / 0.59) for the `x86_64-pc-windows-gnullvm` target with Rust's bundled `rust-lld` linker; the exe now uses the Universal C Runtime that ships with Windows 10/11. Build once needs `rustup target add x86_64-pc-windows-gnullvm` and `rustup component add rust-mingw-x86_64-pc-windows-gnullvm`. · Сборка на свежих библиотеках `windows` под цель gnullvm встроенным компоновщиком; готовый exe опирается на системную библиотеку C из Windows 10/11.
- Code layout: `main.rs`, `ui.rs`, `clock.rs` and `live.rs` are split into folders (`app/`, `menu/`, `winproc/`, `ui/`, `clock/`, `live/`); one GDI+ loader instead of three; the desktop wallpaper COM interface comes from the `windows` crate instead of a hand-written table. · Четыре больших файла разобраны на папки; GDI+ подключается в одном месте; интерфейс обоев Windows берётся из библиотеки.
- Settings with a fixed set of values (clock style, position, wallpaper source, live mode…) are typed in the code instead of compared as text; `config.ini` keeps the same keys and words. An unknown word typed by hand now reads as the default and is replaced by it on the next save. · Настройки с закрытым набором значений в коде стали типами; `config.ini` не изменился. Незнакомое слово читается как значение по умолчанию и заменяется им при следующем сохранении.
- Tests: 763 instead of 21 (parsers, config, installer strings, update checks, menu ranges, clock layout and drawing, live-wallpaper protocol). CI also runs `cargo fmt --check` and `cargo clippy -D warnings`; every `unsafe` block must carry a `// SAFETY:` comment; Dependabot watches Rust crates too. · Тестов 763 вместо 21; в автосборке — проверка оформления и clippy; у каждого `unsafe` — пояснение; Dependabot следит и за библиотеками Rust.

## [0.8.0] — 2026-11-16
### Fixed · Исправлено
- After picking categories, the new wallpaper actually comes (the delayed re-pick never ran). · Подбор после смены категорий снова работает.
- Per-monitor favorites/hide use a fresh picture of which wallpaper is on which screen (after monitors change or RDP), and hiding a picture shown on two screens changes both. Explorer is no longer queried from the main thread. · Мониторы: свежие данные, Explorer не тормозит часы.
- If the wallpaper changed while the desktop was covered by maximized windows, the old picture could stay visible after minimizing them. Now Hora re-applies the wallpaper and refreshes the clock background as soon as the desktop is visible again. · Старые обои после сворачивания развёрнутых окон.
- Leftovers of an installed update are also cleaned up during the daily update check, not only at the next start. · Остатки обновления убираются и при ежедневной проверке.

### Added · Добавлено
- Several monitors with different wallpapers: "Add to favorites" and "Don't show again" ask which screen (tray menu), the settings window has ♥ and 🚫 buttons on each monitor's thumbnail, and the hotkeys act on the monitor under the mouse. Hiding a wallpaper changes only that monitor. · Избранное и «не показывать» для каждого монитора отдельно.
- Hotkey **Win+Alt+X** — don't show this wallpaper again (`hotkey_ban`). · Горячая клавиша «не показывать».
- An installed copy turns on "Start with Windows" on its first run (the portable one doesn't). · Установленная копия сама включает автозапуск.

### Changed · Изменено
- Clicking several categories in a row starts one wallpaper pick after you stop (1.2 s), not one per click. If a category has nothing new, Hora tries another selected one before the fallback. · Один подбор после серии щелчков; при пустой категории — другая.

## [0.7.0] — 2026-11-14
### Added · Добавлено
- 16 new wallpaper categories (34 in total), including **ASCII art**, pixel art, cyberpunk, synthwave, low poly, flowers, waterfalls, northern lights, planets, Japan and cats. · 16 новых категорий обоев, в том числе ASCII-арт.
- Global hotkeys: **Win+Alt+N** — next wallpaper, **Win+Alt+H** — add to favorites, **Win+Alt+O** — open settings (change them in `config.ini`: `hotkey_next`, `hotkey_fav`, `hotkey_open`; a combination taken by another program is marked in Settings → Other). · Горячие клавиши.
- Pixel scoreboard: soft **glow** around the dots and an optional **blinking colon** (also for Block pixels). · Свечение точек и мигающее двоеточие.
- The settings window remembers its size, position and maximized state. · Окно настроек запоминает размер и положение.
- Two new clock styles: **Pixel scoreboard** (LED dots) and **Block pixels** (chunky squares). · Стили «Пиксельное табло» и «Блочный пиксель».
- The settings window can be resized and maximized; on wide screens the content stays in a centered column. · Окно настроек можно растягивать и разворачивать.
- Test that every Russian label has an English translation (199 strings in code, 67 menu items). · Тест полноты английского перевода.
- "Versions and compatibility" section in the README: SemVer, config compatibility, signed updates. · Раздел «Версии и совместимость».

### Changed · Изменено
- Clock styles have short, clear names ("Big time", "Split letters", "Analog"…) — the preview shows what each looks like. · Понятные названия стилей.

### Fixed · Исправлено
- Crash in USER32 (DrawText) when the settings window drew an empty string — e.g. the Weather page while weather data wasn't loaded. Crash reports now also include the accessed address and the call stack inside Hora. · Падение в USER32 из-за пустой строки в окне настроек; отчёт о падении подробнее.
- Nature, Mountains and other photo categories showed game and digital art: the tag is now required and game/digital art is excluded. When Wallhaven is unreachable, the fallback takes only cached pictures of the selected categories (and never your own folder unless the source includes it). Narrow categories no longer report "nothing found" because of a random empty page. · Природа/Горы больше не показывают игры.
- Changing categories while a wallpaper was being picked was ignored; now Hora picks again with the new categories. · Смена категорий во время подбора больше не теряется.
- A wallpaper, weather or update result that arrived while Hora was busy could get stuck. · Результаты больше не застревают.
- Resizing the settings window could pile up thumbnails in memory. · Память при растягивании окна.
- `--silent` now works in any position (`HoraSetup.exe --all-users --silent`). · Ключи тихой установки в любом порядке.
- Pixel styles ignored their own fonts when a font was picked in Appearance (e.g. Michroma) and were drawn without pixels. Now the style always brings its font; Block pixels get a hard offset shadow. · Пиксельные стили всегда рисуются своим шрифтом; у блочного — жёсткая тень.
- Crash when the settings window was minimized after it became resizable (the clock preview got a negative width). · Падение при свёрнутом окне настроек.
- "All users" updates: the elevation request always waits for the UAC answer, fresh update files are never cleaned up mid-update, and the log says whether rights were declined or the replacement failed. · Обновление «для всех»: надёжнее ожидание UAC, понятный журнал.
- The installer window title is now translated ("Hora Setup"), and its question reads more naturally in English. · Заголовок установщика переведён.
- Updating after a long time no longer goes step by step (0.4 → 0.5 → 0.6): right before installing, Hora asks GitHub again and installs the newest version. · Обновление больше не идёт по ступенькам: перед установкой Hora перепроверяет последнюю версию.

## [0.6.0] — 2026-11-14
### Added · Добавлено
- Crash handling: the reason goes to `crash.txt`, Hora restarts itself once (not more often than every 2 minutes) and offers to report the error on GitHub with a prefilled form. Nothing is sent automatically. · Перехват падений: причина в `crash.txt`, один автоперезапуск, предложение сообщить об ошибке.
- Settings → Other → **Report a problem**: opens the bug form with version and Windows filled in. · Кнопка «Сообщить о проблеме».
- Config compatibility test: `config.ini` files from all previous versions keep working. · Тест совместимости `config.ini`.

## [0.5.1] — 2026-11-13
### Added · Добавлено
- Silent install and uninstall for winget and admins: `HoraSetup.exe --silent [--all-users]`, `Hora.exe --uninstall --silent`. · Тихая установка и удаление без окон.
- Automatic build and tests on GitHub Actions. · Автосборка и тесты на GitHub.

## [0.5.0] — 2026-11-13
### Added · Добавлено
- Two new pixel fonts with Latin and Cyrillic: **Hora Pixel** (LED dots, like a scoreboard) and **Hora Block** (chunky block pixels). · Два новых пиксельных шрифта с кириллицей: «табло» из точек и блочный.
- Version info in the exe (Properties → Details; Task Manager shows "Hora"). · Версия в свойствах exe.
- Contributing guide, security policy, issue templates, this changelog. · Правила участия, политика безопасности, шаблоны задач, журнал изменений.

### Changed · Изменено
- LICENSE is now the plain MIT text (font licenses stay in `assets/fonts/OFL-*.txt`), so GitHub recognizes it. · LICENSE — чистый текст MIT.

## [0.4.0] — 2026-11-13
### Added
- One-click updates from GitHub Releases, verified with an ECDSA P-256 signature. · Обновления в один щелчок с проверкой подписи.

## [0.3.0] — 2026-11-13
### Added
- English interface for settings, tray menu and installer. · Английский интерфейс.

## [0.2.0] — 2026-11-13
### Added
- First public release: wallpapers from Wallhaven or a folder, 12 clock styles, weather, favorites and blacklist, live wallpapers (effects and video, incl. Wallpaper Engine video), installer and portable version. · Первый публичный выпуск.

[Unreleased]: https://github.com/dark-knight-soul/hora/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/dark-knight-soul/hora/compare/v0.8.0...v1.0.0
[0.8.0]: https://github.com/dark-knight-soul/hora/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/dark-knight-soul/hora/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/dark-knight-soul/hora/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/dark-knight-soul/hora/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/dark-knight-soul/hora/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/dark-knight-soul/hora/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/dark-knight-soul/hora/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/dark-knight-soul/hora/releases/tag/v0.2.0
