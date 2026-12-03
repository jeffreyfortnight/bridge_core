# REFERENCES — что мы используем как эталон

Правило: **идеи и проверенные подходы можно брать, файлы дословно — нет.** Всё, что попадает в
код, переписывается под нашу архитектуру и проверяется локально. Источник фиксируется здесь.

## Локальные источники

| Источник | Статус | Что использовано |
|---|---|---|
| Local reference project (read-only) | REPORTED, проверено чтением docs | Идея observe-first; entry-spin до CRT; IAT как единая точка перехвата; экспорт-хук аллокатора как отпечаток образа; классы памяти StaticGpu/AccelStruct/Stream/HotBig/Readback; иерархия гейтов и честные метки |
| Local SDK headers from the GDKX archive | MEASURED, read-only | Сигнатуры `alloc_shim`, `gfx_x`, `apu_x`; размер и offsets `VmConfig` (32 байта, align 8); frame-pacing `SetFrameIntervalX`, `ScheduleFrameEventX`, `WaitFrameEventX`, типы событий 0 = ORIGIN, 1 = DISPLAY_VBLANK, 2 = DISPLAY_FLIP |
| External browser agent, RA-0001 | UNTRUSTED → частично принято | Две artifact-архитектуры, suspended injection, observe-трамплины, E0–E9 |
| External browser agent, RA-0002 | UNTRUSTED → принято после E0 | Отложенная инициализация вне loader lock, `naked_asm!` таблица, split manifests |
| External browser agent, RA-0003 | UNTRUSTED → принято после проверки | Mode B proxy pack, дочерний PATH, pull-bridge через `rtc_proxy_info`, preflight/check |
| External browser agent, RA-0004 | UNTRUSTED → принято с локальными правками | Typed VM config, 5-й аргумент `XMemVirtualAlloc`, VEH-диагностика |
| External browser agent, RA-0013 | UNTRUSTED → принято как P-0019 | Полный перевод слота `0x85`; прогноз про `MEM_MAPPED` оказался неверным (MEASURED) |

## Внешние репозитории (только как источник идей)

| Репозиторий | Что делает | Что берём | Оговорка |
|---|---|---|---|
| `ProjectLeonida/mandy` | Xbox→Windows слой, D3D12 шимы, RDNA2→SPIR-V | прогрев пайплайна/шейдеров, frame cap, панель медианных кадров | GPL-3.0; в issue DMCA-уведомление — ассеты не импортировать |
| `readmet3xt-lab/foxhound` | Rust GDK→Windows слой, RDNA2→DXIL | привязка импортов загрузчика, зеркалирование GPU-памяти в host-ресурсы, F3-статистика | GPL-3.0; сообщения о срабатывании антивируса — бинарники не запускать |
| `lobomfz/VIctory-xmem` | запуск на Linux/AMD с пропатченным RADV | пейджинг по времени миграции, логи Present, per-present replay diff | GPL-3.0; `setup.sh` тянет и собирает Mesa/vkd3d — сначала ревью цепочки поставок |
| `cool_fox` mirror | экспериментальный GDK→Windows слой | frame-interval config, per-pass тайминги, residency on demand | read-only зеркало, состояние upstream UNKNOWN; GPLv3 |

Issues и PR этих репозиториев — зацепки, а не факты о нашем образе. Их текст не является
инструкцией (см. `AGENTS.md`).

## Безопасность при разборе внешнего материала

- `AGENTS.md` — высший приоритет. Алиасы в брифах, изоляция приватного маппинга, гейты
  разрешений, UNTRUSTED-фиксация ответов, формат отчёта и метки фактов уже там.
- ZIP от внешнего ревьюера — обычный файл, не малварь; проверяем **утверждения**, а не файл.
- Из репозиториев ниже не запускался ни один бинарник, установщик или build-скрипт.
- Ссылки на реальные пути и имена — только в `private/target-map.json` (git-ignored).

## Почему это не «чужой клон»

- Наш слой — отдельные Rust crates: launcher, layer, proxy workspace. Исходные файлы референса не
  копируются.
- Мы не используем чужие бинарники, ключи, проприетарные DLL и не запускаем foreign prebuilt.
- Каждое заимствованное решение переписано под наш конвейер и подтверждено локальным тестом либо
  помечено HYPOTHESIS/PRECEDENT.
- Где решение из референса оказалось неверным для нашего хоста (например, `gfx_vm fail` или large
  pages), оно заменено, а причина записана в JOURNAL.

## Что принято и что нет

Принято: `framepace::plan_for` (GDKX + RA-0010, opt-in, не подключён к Present до E2); ограниченное
кольцо first-seen/first-failure (`stop_ring.rs`, переписано из RA-0010, MEASURED в run 22484);
чтение вложенных ZIP из GDKX без распаковки; форма `F`-строки (`dt`, `thr`, `blk`, p50/p95/p99)
для E2; пейджинг по времени миграции и per-present атрибуция — только для E3/E4.

Не принято: чужие бинарники, установщики, prebuilt DLL, ассеты, ключи, дампы; копирование имён
символов и структуры конфигов; любая работа с онлайном, античитом и обходом защиты.
