# ROADMAP — bridge_core

Фазы и критерии выхода. Повествование и детали прогонов — в `docs/JOURNAL.md` и `docs/STATE.md`.
Гейты перепрыгивать нельзя: каждая фаза закрывается логом, записью в JOURNAL и откатом.

## Северная звезда

Слой совместимости, который запускает образ в read-only папке, даёт честные измерения и позволяет
управлять памятью и картинкой без потери качества. Приоритет — стабильный запуск и честные данные,
не FPS.

## Target envelope (REPORTED, 2026-12-02)

Источник — закрытый проект, **не наш замер**. Условия источника: Ryzen 7 5800X3D / 32 GB /
RTX 5070 Ti, Series X, 4K DLSS Quality, Chapter 1 Boat Scene, RT OFF. Наши условия отличаются,
поэтому сравнение только по нормализованным метрикам кадра.

| Метрика | REPORTED source | Цель | STRETCH |
|---|---|---|---|
| Submitting thread total | 63.7 → 26.2 ms | ≤ 26.2 ms | ≤ 20 ms |
| Copies in card memory | 12.8 → 1.7 ms | ≤ 1.7 ms | ≤ 1.2 ms |
| CPU buffer copies / frame | 24.5–30.8 → 8.4–14.3 ms (41–56 MB) | ≤ 14.3 ms и ≤ 56 MB | ≤ 8 ms и ≤ 40 MB |
| SEND_OWN runs / bytes | 446 / 31.5 MB → 48 / 16.9 MB | ≤ 48 runs, ≤ 16.9 MB | ≤ 32 runs, ≤ 12 MB |
| GPU→CPU copy-back | 22.5–27.7 → 8.7–11.9 ms (2.0–2.4 MB) | ≤ 11.9 ms и ≤ 2.4 MB | ≤ 7 ms и ≤ 1.8 MB |
| Front-pass refresh + join | 16.0 + 2.1 → 9.2 + 0.62 ms | ≤ 9.2 + 0.62 ms | ≤ 7 + 0.4 ms |
| Command-list steps | 33.9 → 16.4 ms | ≤ 16.4 ms | ≤ 12 ms |
| Write-watch queries | 7.9 → 5.0 ms | ≤ 5.0 ms | ≤ 4 ms |
| Sending lists + Present on submit | 3.3 → 0.0 ms | 0 ms | 0 ms + нет регресса Present |
| Submit-thread sweep | 1.7 → 0.0 ms | 0 ms | 0 ms |
| Result FPS | 14.7 → 22.2 (+51%) | ≥ 22.2 fps в сопоставимой сцене | ≥ 25 fps render при 1440p DLSS Q, RT OFF; затем FG |

Правило: STRETCH — цель, а не измерение. Ни одна строка не считается достигнутой без нашего лога с
dt/counters и p50/p95/p99.

## E0 — офлайн-сборка (DONE, MEASURED)

Критерий: `cargo build --release --locked` зелёный в обоих воркспейсах, без внешних crates.

## E1 — загрузка и режим B (DONE, MEASURED)

Критерий: entry point достигнут; `rtc-proxy-build check` OK; рекурсивная проверка импортов OK.

## E1c–E1k — контракты запуска (IN PROGRESS, фаза E1k)

Закрыто шестнадцать стен (таблица и патчи — в `docs/STATE.md` и `docs/patches/`). Текущий стоп —
компиляция одного DXIL-проекта BVH-билдера внутри драйвера NVIDIA (P-0032, ADR-0007 исправлен).
Критерий выхода: образ живёт дольше первого тика, лог содержит `IDENT`, `PATCH`, `PFIRST`.
`IDENT` и `PATCH` подтверждены, `PFIRST` — нет.

Подфазы:

- E1k-a: принять или опровергнуть NO_FIT для слота `0x85` (`docs/adr/ADR-0002-slot85-no-fit.md`).
  ЗАКРЫТО: NO_FIT был арифметикой; ресурс создаётся при `RTC_PHYS_MAP_ALIGN=reservation`.
- E1k-b: трассировка производителя булева у `IMG+0x2478440`. ЗАКРЫТО: булево проходит.
- E1k-c: консольный ABI дескрипторного хипа (`P-0022`), затем первый тик и переход к E2.
- E1k-d: консольные ABI-вызовы инициализации (размеры аллокаций, committed resource).
  ЗАКРЫТО: P-0023, P-0024.
- E1k-e: модель дескрипторных хендлов (арена, ADR-0006), затем первый тик.

## E2 — первый честный кадр

Present/vtable hook (L1), строка `F` с `dt`, `thr`, `blk`, счётчиками слотов.
Критерий: p50/p95/p99 за 5 минут, сравнение со слоем и без него в observe mode.

## E3 — память: наблюдение

Write-watch, heat по 64 КБ-плиткам, классы StaticGpu/AccelStruct/Stream/HotBig/Readback.
Критерий: воспроизводимая атрибуция байт и диапазонов; никаких оптимизаций до данных.

## E4 — память: политика

VRAM copy-once, upload ring, батчинг, direct только по измеренному heat.
Критерий: 30 минут без падений, VRAM headroom ≥ 1 ГБ, p95 кадра не хуже базлайна.

## E5 — картинка и скорость

Разрешение и профиль, проверка delta-time, затем DLSS SR/FG/Reflex только через capability-реестр.
Критерий: выбранные режимы подтверждены live, список не хардкодится.

## Откат

Каждый typed wrapper и каждый патч имеют `enable=false` или env-политику. Откат — вернуть
предыдущий exports/build и пересобрать. Payload не трогаем никогда.
