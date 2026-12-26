# Архитектура FRustless-KDE

Приоритет — Linux, Plasma 6, Wayland. Код общего движка и остальные бэкенды унаследованы от [frame-rust](https://github.com/aliumutidiz/frame-rust). Пользовательский интерфейс, движок и рабочий стол живут в разных процессах. В `plasmashell` загружаются только QML и небольшой модуль Qt для связи с указателем, а не Rust-рендерер и не браузер обоев.

```mermaid
flowchart LR
  UI[frame-ui / WebKitGTK] --> S[Supervisor]
  S -->|запуск и IPC| W[frame-tools]
  Steam[Steam / локальные каталоги] --> L[frame-scene + frame-pkg]
  L --> W
  W --> R[frame-render / wgpu Vulkan]
  W --> V[frame-video / libmpv EGL]
  W --> B[frame-web / WebKitGTK]
  JS[frame-script / QuickJS] <--> R
  A[frame-audio] --> R
  R & V & B --> H[Wayland surface]
  H -->|DMA-BUF или SHM| Q[Qt Wayland Compositor]
  Q --> P[Plasma / KWin]
  P -->|события окна рабочего стола| I[WallpaperPointer / Qt]
  I -->|wl_pointer| H
```

### Жизненный цикл

1. `crates/ui/src/main.rs`, `app.rs`, `assets/` — менеджер, трей, IPC, локализованный HTML. `crates/scene/src/config.rs` читает настройки. `updater.rs` проверяет `Bilazzzz/FRustless-KDE`; на Linux пользователь переходит к странице релиза, MSI не устанавливается.
2. `crates/scene/src/{steam,library}.rs` обнаруживают проекты, пресеты и каталоги ресурсов. Числовой ID папки подписки Steam имеет приоритет над чужим `workshopid` внутри перепубликации. Для пользовательских папок приоритет остаётся у метаданных.
3. `crates/ui/src/supervisor.rs` управляет процессами по мониторам, передачей звука и сменой обоев. `linux/process.rs` различает установленный `frustless-kde-tools` и Cargo-бинарник `frame-tools`; поиск через `PATH` не используется. В `linux/worker.rs` — завершение и ожидание дочернего процесса.
4. `crates/tools/src/main.rs` разбирает `run-wallpaper` и выбирает движок. `phase4b.rs` — интерактивная сцена, `phase3.rs` — веб, `linux.rs` — диагностика. Режим паузы отделён от выбранного FPS. Не смешивать размер сцены, масштаб рендеринга и размер монитора.

### Путь кадра

| Компонент | Задача | Проверять при проблемах |
|---|---|---|
| `crates/pkg/src/tex.rs` | TEXB, расширенные заголовки, mip-уровни, контейнеры изображений/видео | Смещение, формат, `condition_json`, длины, лимиты декомпрессии |
| `crates/render/src/context.rs`, `texture.rs` | Выбор адаптера, surface, запрос устройства, BC, память | Программный адаптер, формат поверхности, память, потеря устройства |
| `crates/render/src/we_shader.rs` | Комбинации и include, преобразования GLSL → Naga → WGSL | `SHADER_CACHE_VERSION`, невызванные функции после препроцессора, фактическое число эффектов |
| `crates/render/src/scene_renderer.rs` | Слои, проходы эффектов, текст, частицы, модели, анимация, композиция | `Scene Stats`, размеры промежуточных текстур, исходные включатели эффектов |
| `crates/script` / `crates/audio` | QuickJS, обработчики курсора, аудиобуферы и системные медиа | Исключения `init`, состояние слоёв, источник PulseAudio/PipeWire |
| `crates/video` | Декодирование libmpv, EGL | `hwdec`, `dropped`, выходной формат, контекст GL; VA-API не равнозначен Vulkan |
| `crates/web/src/linux` | Отдельный WebKit, локальный сервер обоев, настройки JS | Видимость, origin, флаг интерактивности, разрешения и sandbox |

### Контракт Plasma

- `linux/plasma/io.github.Bilazzzz.frustless_kde.wallpaper/contents/ui/bridge/Desktop.qml` — закрытый Wayland-сервер Qt, сокет `$XDG_RUNTIME_DIR/frustless-kde-plasma-…`. `Display.qml` создаёт вывод на экран, связывает `frustless-kde-wallpaper@<connector>` с нужным экраном и показывает поверхность через `WaylandQuickItem`.
- `crates/desktop-host/src/linux/{backend,wayland,monitor,window,host,pointer}.rs` выбирают сервер, проверяют возможности импорта, строят физические координаты и доставляют события. Наличие `wl_shm` само по себе не доказывает ускорение. Не задавать `QT_WAYLAND_HARDWARE_INTEGRATION` глобально из worker: к этому моменту Qt уже запущен в другом процессе.
- `linux/plasma/pointer.cpp` наблюдает **только** за событиями связанного `QQuickWindow`. `mapFromScene` / `mapToSurface` преобразуют координаты. События доставляются через `QWaylandSeat`, не через глобальное чтение устройств. Фильтр возвращает `false`, не забирает клавиатуру и не заменяет курсор Plasma. WebKit без разрешения имеет пустую область ввода. Клики по самим значкам также могут достичь разрешившей ввод страницы.
- `linux/plasma/build-input.sh` использует `moc` и системный Qt через `pkg-config`. Библиотека кладётся рядом с QML в `input/`, не хранится в git. Не переносить случайную сборку Qt-плагина между разными версиями системы. После обновления загруженного плагина нужен новый сеанс Plasma.

### Границы поставки

`linux/packaging/common.sh` создаёт `usr/` для пакетов. `linux/install-local.sh` устанавливает подмножество в `~/.local` без GNOME-расширения, обновляет файлы заменой, не переключает обои. Пути и рабочая диагностика — в [README](README.md). Состояние проверок — в [COMPATIBILITY](COMPATIBILITY.md). Сценарии CI не заменяют тест нативного импорта на физической видеокарте.
