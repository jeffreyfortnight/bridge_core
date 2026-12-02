# ROADMAP — bridge_core

Принцип: гейты перепрыгивать нельзя. Каждая фаза = JOURNAL + STATE + критерий выхода + откат.

## Северная звезда

Слой совместимости, который запускает образ в read-only папке, даёт честные измерения и eventually позволяет управлять памятью/картинкой без снижения качества. Сейчас приоритет — стабильный запуск и честные данные, не FPS.

## E0 — офлайн-сборка (DONE, MEASURED)

- Workspace `rtc/` и `proxy/` собираются из исходников, без внешних crates.
- Критерий: `cargo build --release --locked` green, бинарники и экспорты проверены.

## E1 — загрузка и режим B (DONE, MEASURED)

- Proxy-DLL для всех реально недостающих модулей, child PATH, entry-spin injection.
- Критерий: entry point достигнут; `rtc-proxy-build check` OK; рекурсивная проверка импортов OK.

## E1c — контракты запуска (IN PROGRESS)

- Typed wrappers для `XMemVirtualAlloc`, `D3D12ConfigureVirtualMemoryX`.
- Локально добавлены strip large pages, region_bridge, VEH trace.
- Критерий выхода: образ живёт дольше первого тика, лог содержит `IDENT`, `PATCH`, `PFIRST`.
- Текущий факт: breakpoint смещён на `IMG+0x1d8e505`; следующий контракт в RQ-0005.

## E2 — первый честный кадр

- Present/vtable hook (L1), строка `F` с `dt`, `thr`, `blk`, счётчиками слотов.
- Критерий: p50/p95/p99 за 5 минут, сравнение со слоем и без него в observe mode.

## E3 — память: наблюдение

- Write-watch, heat по 64 КБ-плиткам, классы StaticGpu/AccelStruct/Stream/HotBig/Readback.
- Критерий: воспроизводимая атрибуция байт и диапазонов; никаких оптимизаций до данных.

## E4 — память: политика

- VRAM copy-once, upload ring, батчинг, direct только по измеренному heat.
- Критерий: 30 минут без падений, VRAM headroom ≥ 1 ГБ, p95 кадра не хуже базлайна.

## E5 — картинка и скорость

- Разрешение/профиль, проверка delta-time, затем DLSS SR/FG/Reflex только через capability-реестр.
- Критерий: выбранные режимы подтверждены live, список не хардкодится.

## Откат

Каждый typed wrapper и каждый патч имеют режим `enable=false` или env-политику. Откат = вернуть предыдущий exports/build и пересобрать; never трогать payload.
