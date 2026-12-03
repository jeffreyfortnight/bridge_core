# ROADMAP — bridge_core

Принцип: гейты перепрыгивать нельзя. Каждая фаза = JOURNAL + STATE + критерий выхода + откат.

## Северная звезда

Слой совместимости, который запускает образ в read-only папке, даёт честные измерения и eventually позволяет управлять памятью/картинкой без снижения качества. Сейчас приоритет — стабильный запуск и честные данные, не FPS.

## Target envelope — закреплено 2026-12-02

Источник: `docs/inbox/RA-0005/targets_screenshot.png`. **REPORTED**, закрытый проект Whiplash NVIDIA (Victory base), не наш замер. Условия источника: Ryzen 7 5800X3D / 32 GB / RTX 5070 Ti, Series X, 4K DLSS Quality, Chapter 1 Boat Scene, RT OFF. Наши условия отличаются (другой CPU/GPU и 1440p), поэтому сравнение — по normalize-метрикам кадра, а не по «как есть».

| Метрика | REPORTED source | REPORTED target (должны достичь) | STRETCH (приоритет — превзойти) |
|---|---|---|---|
| Submitting thread total | 63.7 → 26.2 ms | ≤ 26.2 ms | ≤ 20 ms |
| Copies in card memory | 12.8 → 1.7 ms | ≤ 1.7 ms | ≤ 1.2 ms |
| CPU buffer copies / frame | 24.5–30.8 → 8.4–14.3 ms (41–56 MB) | ≤ 14.3 ms и ≤ 56 MB | ≤ 8 ms и ≤ 40 MB |
| SEND_OWN runs / bytes | 446 / 31.5 MB → 48 / 16.9 MB | ≤ 48 runs, ≤ 16.9 MB | ≤ 32 runs, ≤ 12 MB |
| GPU→CPU copy-back | 22.5–27.7 → 8.7–11.9 ms (2.0–2.4 MB) | ≤ 11.9 ms и ≤ 2.4 MB | ≤ 7 ms и ≤ 1.8 MB |
| Front-pass refresh work + join | 16.0 + 2.1 → 9.2 + 0.62 ms | ≤ 9.2 + 0.62 ms | ≤ 7 + 0.4 ms |
| Command-list steps | 33.9 → 16.4 ms | ≤ 16.4 ms | ≤ 12 ms |
| Write-watch queries | 7.9 → 5.0 ms | ≤ 5.0 ms | ≤ 4 ms |
| Sending lists + Present on submit | 3.3 → 0.0 ms | 0 ms | 0 ms + нет регресса Present |
| Submit-thread sweep | 1.7 → 0.0 ms | 0 ms | 0 ms |
| Result FPS | 14.7 → 22.2 (+51%) | ≥ 22.2 fps в comparability-сценарии | ≥ 25 fps render при 1440p DLSS Q, RT OFF; затем FG-лестница |

Правило: STRETCH — цель, а не измерение. Ни одна строка не может быть названа «достигнутой» без нашего лога с dt/counters и p50/p95/p99. Приоритет пользователя: **превзойти**.

## E0 — офлайн-сборка (DONE, MEASURED)

- Workspace `rtc/` и `proxy/` собираются из исходников, без внешних crates.
- Критерий: `cargo build --release --locked` green, бинарники и экспорты проверены.

## E1 — загрузка и режим B (DONE, MEASURED)

- Proxy-DLL для всех реально недостающих модулей, child PATH, entry-spin injection.
- Критерий: entry point достигнут; `rtc-proxy-build check` OK; рекурсивная проверка импортов OK.

## E1c–E1k — контракты запуска (IN PROGRESS, фаза E1k; REPORTED из STATE/HANDOFF)

- Typed wrappers для `XMemVirtualAlloc`, `D3D12ConfigureVirtualMemoryX`.
- Локально добавлены strip large pages, region_bridge, VEH trace.
- Закрыты семь стен: storage factory, drive view, archive open, physical pages, real device, struct-return ABI, child objects (`P-0008`…`P-0014`).
- Критерий выхода остаётся прежним: образ живёт дольше первого тика, лог содержит `IDENT`, `PATCH`, `PFIRST`. `IDENT`/`PATCH` подтверждены в логе run 28720, `PFIRST` — нет.
- Текущий факт (REPORTED): device, queues, fences, allocators и command lists создаются с `hr=0x0`; консольные слоты list `0x418`/`0x420` отвечают `S_OK`. `RA-0008`/`RA-0009` зафиксированы как UNTRUSTED, `RA-0010` — как безопасный архив с проверяемыми утверждениями; встроены локально переписанные диагностика и контракты (P-0015…P-0017).
- MEASURED (run 21252): placeholder reserve/split/replace через `VirtualAlloc2` и physical-page map/unmap через `MapViewOfFileEx`/`UnmapViewOfFile` возвращают успех (`gle=0`). Unit-тесты 29/29 alloc_shim + 52/52 gfx_x зелёные, `check --exe` OK.
- Stop (MEASURED): `IMG+0x19f4f58`, `rax=0`. Из четырёх `call rel32` перед `int3` напрямую проверяется только последний — `IMG+0x2478440` (return address `IMG+0x19f4f54`), `test al,al; jne +1; int3`.
- RA-0013/P-0019 (MEASURED): честный opt-in перевод слота `0x85` (`RTC_DEV_SLOT85_IMPL=1`) получает `riid=ID3D12Resource`, `MEM_MAPPED`, `OpenExistingHeapFromAddress hr=0x0`, но реальный `CreatePlacedResource` отвечает `E_INVALIDARG (0x80070057)`. Стоп не сдвинулся. Авторитетная сигнатура и причина отказа — UNKNOWN.
- GDKX подтвердил сигнатуры frame pacing и event types; `SetFrameIntervalX` может вернуть `S_FALSE`, но мы оставили `S_OK` ради DIAG-ONLY преемственности — это возможный источник ошибки.
- Следующий шаг: отправить `docs/outbox/RQ-0014.md` — спросить контракт слота `0x85` и причину `E_INVALIDARG`. `RTC_FRAMEPACE_X`, `RTC_DEV_SLOT85_IMPL`, `RTC_HWBP_TRACE` и `RTC_DEV_EXPERIMENT_S_OK_85` остаются off по умолчанию. Списки внешних репозиториев — `docs/REPOSITORY_REVIEW.md`.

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
