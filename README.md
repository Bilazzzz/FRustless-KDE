<p align="center">
  <img src="docs/assets/frustless-kde.svg" width="100%" alt="FRustless-KDE · Live wallpapers for Plasma 6 · Wayland" />
</p>
<p align="center">
  <a href="#install"><img src="https://img.shields.io/badge/Установка-Linux-2088FF?style=for-the-badge&amp;logo=linux&amp;logoColor=white" alt="Установка" /></a>
  <a href="COMPATIBILITY.md"><img src="https://img.shields.io/badge/Plasma_6-совместимость-1D99F3?style=for-the-badge&amp;logo=kde&amp;logoColor=white" alt="Совместимость" /></a>
  <a href="docs/BENCHMARKS.md"><img src="https://img.shields.io/badge/Vulkan-замеры-6F5CE7?style=for-the-badge&amp;logo=vulkan&amp;logoColor=white" alt="Замеры" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/GPL-3.0_only-118579?style=for-the-badge" alt="GPL-3.0-only" /></a>
</p>

**FRustless-KDE** — форк [frame-rust](https://github.com/aliumutidiz/frame-rust) для Linux и KDE Plasma 6 на Wayland. Он открывает сцены Wallpaper Engine, локальное видео и веб-обои прямо на рабочем столе Plasma. Для запуска уже скачанной библиотеки не требуется постоянно держать открытым интерфейс Wallpaper Engine.

Цель — сохранить чёткость, анимацию, шейдеры и реакцию на мышь без лишних затрат памяти. Форк не снижает разрешение или частоту обновления ради результатов тестов.

> **Кандидат в v1.0.0.** Релиз ещё не опубликован. Установка — из исходников ветки `main`. Старый тег `v1.0.0` унаследован от frame-rust, это **не** сборка форка. [Отчёт о проверке](COMPATIBILITY.md) · [Известные ограничения](#known-limitations) · [Сообщить о проблеме](https://github.com/Bilazzzz/FRustless-KDE/issues/new/choose)

### Что изменилось относительно оригинала

| | FRustless-KDE |
|---|---|
| **Рабочий стол** | Отдельный тип обоев Plasma. Qt-модуль наблюдает за движением и левой кнопкой мыши без захвата клавиатуры и перехвата кликов Plasma. Для WebKit клики разрешаются отдельно. |
| **Совместимость** | ID каталога Steam, условные PNG в TEXB0004, старые эффекты с `null`, обмен буферов Fluid Simulation и импорт изображений, MP4 и GIF из пресетов. |
| **Освещение** | Материалы `genericimage3` и `generic3` получают точечный свет `lpoint`, включая изменение интенсивности через SceneScript. |
| **Сглаживание сцен** | Выкл. · FXAA · MSAA 2× · 4× · 8×. Сохраняем эффекты, даже если для этого нужно перейти на FXAA. |
| **Ресурсы** | Загрузка миниатюр у видимой области, общие конвейеры текста, повторное использование видеобуферов и прямой вывод MSAA для совместимых сцен. [Замеры по сценам](docs/BENCHMARKS.md) при том же разрешении и FPS. |
| **Ускорение** | Vulkan по умолчанию, автоматический переход на OpenGL через EGL или прямой выбор OpenGL. Видео — libmpv с аппаратным декодированием, Plasma — импорт буферов Qt Wayland. |
| **Установка** | Отдельные программа, worker, настройки, кэши, сокеты, плагин и автозапуск. Обновления проверяются только в [этом репозитории](https://github.com/Bilazzzz/FRustless-KDE/releases). |

<a id="install"></a>
## Установка

**Проверенная конфигурация:** CachyOS (Arch Linux), Plasma 6, Wayland, Radeon RX 6650 XT, RADV. Используйте актуальную стабильную версию Rust с Cargo. Команды ниже рассчитаны на Arch/CachyOS с установленной Plasma. Для остальных дистрибутивов нужны эквивалентные библиотеки **вместе с заголовками**, Qt 6 Wayland Compositor и его модулем QML.

```bash
sudo pacman -S --needed base-devel git rustup python qt6-declarative qt6-wayland \
  gtk3 gtk-layer-shell webkit2gtk-4.1 mpv alsa-lib libpulse wayland vulkan-icd-loader \
  libglvnd ttf-dejavu xdg-utils xdg-dbus-proxy
rustup toolchain install stable
rustup default stable
```

Если Rust уже установлен не через rustup, не ставьте параллельный пакет. Для сцен нужен драйвер **вашей видеокарты**: предпочтительно Vulkan (например, `vulkan-radeon` для AMD) или аппаратный OpenGL/EGL (`mesa` для AMD и Intel). Для видео проверьте поддержку VA-API или соответствующего декодера драйвера.

```bash
git clone https://github.com/Bilazzzz/FRustless-KDE.git
cd FRustless-KDE
./linux/install-local.sh
```

1. Правой кнопкой по рабочему столу → **Настроить рабочий стол и обои** → тип **FRustless-KDE** → **Применить**. Если плагин не виден или был обновлён в работающей Plasma, выйдите из сеанса и войдите снова.
2. Откройте **FRustless-KDE** из меню приложений или выполните `~/.local/bin/frustless-kde`. Выберите обои из библиотеки и нажмите **Применить**. Для сцен с общими ресурсами нужна ваша установленная копия Wallpaper Engine в Steam.
3. В настройках проверьте масштаб рендера **100%**. Настройте паузу при полноэкранном окне и автозапуск. Не запускайте одновременно два менеджера обоев при входе.

Установщик выполняется **без sudo**. Он не меняет текущие обои, профиль или автозапуск сам. Для обновления из исходников закройте менеджер через меню в трее, выполните `git pull --ff-only` и повторите установку. Linux-версия не заменяет системные пакеты автоматически.

**Переход с тестовой 3.4.0 на 1.0.0.** У форка своя нумерация. Обновляйтесь тем же способом, которым ставили программу. Ваши настройки сохраняются. В Arch, DEB и RPM используется `epoch=1`: префикс `1:` в менеджере пакетов означает приоритет новой серии и не входит в версию приложения. Старый клиент не узнает меньший номер как обновление — переход с 3.4.0 выполните вручную.

### Пакеты для других дистрибутивов (x86_64)

Пока релиз не одобрен, пакеты можно собрать из исходников на целевом дистрибутиве. [CI](https://github.com/Bilazzzz/FRustless-KDE/actions/workflows/packages.yml) проверяет сборку, зависимости, установку и удаление в контейнерах, **не публикуя бинарники**. Это не тест рабочего стола. Нужны актуальный Rust stable и драйвер Vulkan или OpenGL/EGL для вашей видеокарты.

| Система | Из каталога репозитория | Установка локальной сборки |
|---|---|---|
| Fedora 44/45 | `sudo ./linux/scripts/fedora-build-deps.sh` → `./linux/packaging/build-rpm.sh` | `sudo dnf install ./dist/frustless-kde-*.rpm` |
| Ubuntu / Kubuntu 24.04, 26.04 · Debian 13 | `./linux/scripts/ci-build-deps.sh` → `./linux/packaging/build-deb.sh` | `sudo apt install ./dist/frustless-kde_*.deb` |
| Linux Mint 22.x | Те же команды DEB; база Ubuntu 24.04, отдельно в Mint не проверено | `sudo apt install ./dist/frustless-kde_*.deb` |
| Arch / CachyOS | `cd linux/packaging/arch` → `makepkg -si` (VCS, собирает с GitHub) | Установка через `makepkg` |

Скрипты зависимостей устанавливают пакеты в систему. **Не запускайте сборку от root.** Собирайте пакет под конкретную версию ОС, не подменяйте системный Qt. В `dist/` выбирайте только один нужный файл. Не смешивайте пакет с установкой в `~/.local` — локальный плагин может перекрыть системный. Вместо `~/.local/bin` используйте `/usr/bin`. Удаление: `sudo apt remove frustless-kde` / `sudo dnf remove frustless-kde`.

> Для KDE-интеграции нужен сеанс **Plasma 6 Wayland**. В стандартных Cinnamon, MATE, Xfce и Plasma 5 (включая Kubuntu 24.04 по умолчанию) плагин Plasma 6 не работает. Пакет DEB не меняет окружение рабочего стола. Для других дистрибутивов доступна установка из исходников при наличии эквивалентных зависимостей.

### Vulkan или OpenGL?

**Настройки → Качество и производительность → Графический API → Сохранить**. Менеджер перезапускает обои. Масштаб, FPS, сглаживание и эффекты от этого выбора не меняются.

| Режим | Что делает |
|---|---|
| **Vulkan** · по умолчанию | Сначала пробует Vulkan. Если не удаётся создать аппаратное устройство или первую поверхность Wayland, пробует OpenGL. При следующем запуске снова предпочитает Vulkan. |
| **OpenGL** | Сразу открывает EGL на подключении Wayland обоев, без инициализации Vulkan движком. На тестовой Radeon выбран OpenGL 4.6 Core (`radeonsi`). |

Это нативные бэкенды общего движка **wgpu**, без трансляции OpenGL в Vulkan. Настройка действует на сцены, Music и Live2D, а не на KWin, WebKit или видеодекодер. При отсутствии обоих аппаратных путей движок сообщает об ошибке, а не запускает обои на CPU. На старых видеокартах [совместимость проверена частично](COMPATIBILITY.md). Сравните [расход ресурсов](docs/BENCHMARKS.md) именно для своих обоев.

### Как выбрать сглаживание

**Настройки → Качество и производительность → Сглаживание сцен → Сохранить**. По умолчанию — **Выкл.** Настройка не меняет масштаб, видеообои или веб-страницы.

| Режим | Когда выбрать |
|---|---|
| Выкл. | Максимальная резкость исходной текстуры, без дополнительных затрат на AA. |
| FXAA | Недорогая обработка контрастных краёв готового кадра; может смягчить мелкий текст. |
| MSAA 2× / 4× / 8× | Края геометрии, частиц и текста. Для начала попробуйте 4×. Нужна дополнительная VRAM. MSAA не восстанавливает детали исходных картинок. |

Если формат или драйвер не поддерживает число отсчётов, либо сцене нужны читаемая глубина SSAO или плоские отражения, применяется FXAA без отключения эффектов. Фактический режим — строка `Scene AA` при запуске `run-scene` из терминала или `AA` в отчёте `render-scene --aa msaa4x`. [Замеры на RX 6650 XT](docs/BENCHMARKS.md).

### Как проверить ускорение

```bash
~/.local/bin/frustless-kde-tools probe-desktop
~/.local/bin/frustless-kde-tools show-config
```

Ожидайте `Backend: Plasma` и физический размер монитора. При запуске `run-scene` смотрите строку `GPU` (например, `RADV … Vulkan` или `radeonsi … Gl`, не `llvmpipe`). Для видео смотрите `hwdec`, а не только загрузку GPU. [Проверка DMA-BUF и воспроизводимые замеры](docs/BENCHMARKS.md).

### Где хранятся данные

| Назначение | По умолчанию |
|---|---|
| Программа и CLI | `~/.local/bin/frustless-kde`, `~/.local/bin/frustless-kde-tools` → `~/.local/lib/frustless-kde/` |
| Настройки | `~/.config/frustless-kde/settings.json` |
| Кэш и данные | `~/.cache/frustless-kde/`, `~/.local/share/frustless-kde/` |
| Журналы | `~/.local/state/frustless-kde/logs/` |
| Плагин | `~/.local/share/plasma/wallpapers/io.github.Bilazzzz.frustless_kde.wallpaper/` |
| Автозапуск | `~/.config/autostart/io.github.Bilazzzz.frustless_kde.Manager.desktop` |

Настройки XDG имеют приоритет. Библиотека Steam общая: форк не дублирует гигабайты ресурсов. Чтобы вернуться к оригиналу, отключите автозапуск форка, выберите прежний тип обоев и закройте FRustless-KDE. Данные `frame-rust` не требуется удалять.

<a id="known-limitations"></a>
## Что проверено и что нет

В отдельном KWin 51 из 51 проектов дали изображение: **34 сцены, 11 видео, 5 пресетов и 1 веб-страница**. В оригинале 49 из 51 запускались по тому же ID. Кадр не доказывает полное совпадение с Wallpaper Engine. Каждое из 47 локальных превью эффектов изменило изображение при переключении. В двух сценах остаётся исключение скрипта при выключенном музыкальном плеере. Для одной локальной сцены пользователь подтвердил отображение и реакцию мыши на рабочем столе.

- Клики по **значкам** тоже могут быть видны веб-обоям. Разрешайте интерактивность только доверенным страницам. Клавиатура не передаётся этим модулем.
- Не подтверждены HDR, все варианты нескольких мониторов, NVIDIA, Intel и визуальная идентичность каждой сцены. Windows-приложения из Workshop не запускаются как обои в Plasma.
- [Матрица совместимости](COMPATIBILITY.md) · [CPU, GPU, RAM и VRAM](docs/BENCHMARKS.md) · [Архитектура](ARCHITECTURE.md) · [Для разработчиков](AGENTS.md) · [Передача проекта](HANDOFF.md)

---

**Основа:** [aliumutidiz/frame-rust](https://github.com/aliumutidiz/frame-rust) и его участники. **Форк:** [Bilazzzz](https://github.com/Bilazzzz). **ИИ-участие:** GPT 6.3 Astra (обозначение, указанное автором форка). [GPL-3.0-only](LICENSE) · [Сторонние компоненты](THIRD_PARTY_NOTICES.txt). Проект независим от KDE, Valve и Wallpaper Engine. Обои пользователей не входят в поставку.
