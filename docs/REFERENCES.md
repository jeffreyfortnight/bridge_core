# REFERENCES — что мы используем как эталон

Правило: **идеи и проверенные подходы можно брать, файлы дословно — нет.** Всё, что попадает в
код, переписывается под нашу архитектуру и проверяется локально. Источник фиксируется здесь.
`larp`/`VIctory`/`Darner`/`mandy`/`foxhound` — GPL: clean-room, только контракты (факты о
поведении API не охраняются), бинарники не запускаем, контракты перепроверяем нашим GDKX и образом.

## Локальные источники

| Источник | Статус | Что использовано |
|---|---|---|
| Local reference project (read-only) | REPORTED, проверено чтением docs | Идея observe-first; entry-spin до CRT; IAT как единая точка перехвата; экспорт-хук аллокатора как отпечаток образа; классы памяти StaticGpu/AccelStruct/Stream/HotBig/Readback; иерархия гейтов и честные метки |
| Local SDK headers from the GDKX archive | MEASURED, read-only | Сигнатуры `alloc_shim`, `gfx_x`, `apu_x`; размер и offsets `VmConfig` (32 байта, align 8); frame-pacing `SetFrameIntervalX`, `ScheduleFrameEventX`, `WaitFrameEventX`, типы событий 0 = ORIGIN, 1 = DISPLAY_VBLANK, 2 = DISPLAY_FLIP |

## GDKX — источник истины по консольным контрактам (обязательно к использованию)

Архив: `C:/unreal_project/GDKX/Xbox-DEV-2026-10-Microsoft-GDKX-10.0.26100.9661.zip` (~21.9 ГБ).
Это **внешний контейнер** с восемью внутренними ZIP; читать без распаковки: `zipfile` внутри `zipfile`.
Два полезных вложенных архива:

- `Files/2026.10-GDKX-MarkdownDocsOnly.ZIP` — 9041 файл справочника консольного API (`gc/reference/...`,
  `features/graphics/d3d12x/...`). Здесь лежат точные контракты.
- `Files/2026.10-GDKX-SamplesOnly.ZIP` — 9101 файл с примерами и заголовками (`ID3D12XboxCounterSet.h`,
  DirectXTex/DirectXMesh), где бывают нужны layout'ы.

Уже использовано (`d3d12x-differences-from-pc.md`, `id3d12device_createcomputepipelinestatex.md`,
`d3d12xbox_extended_compute_pipeline_state_desc.md`, `d3d12xbox_serialize_compute_pipeline_state.md`,
`d3d12xbox_deserialize_shader.md`), все MEASURED-чтением:

- **`CreateComputePipelineStateX(pBaseDesc, NumExtendedDescs, pExtendedDescs, riid, ppPipelineState)`**, где
  `pBaseDesc` — обычный `D3D12_COMPUTE_PIPELINE_STATE_DESC*`. Наш маппинг головы в PC-дескриптор (P-0029)
  **совпал с официальным контрактом**: голова `{root,{code,size}}` = `pBaseDesc`, а `ext_count` = `NumExtendedDescs`.
- Расширения (`D3D12XBOX_EXTENDED_COMPUTE_PIPELINE_STATE_DESC` → `D3D12XBOX_COMPUTE_SHADER_LIMITS_DESC`) —
  это консольные лимиты шейдера; наш образ передаёт `NumExtendedDescs=0`, транслировать нечего.
- Консольный возврат `S_RUNTIME_COMPILATION` (Xbox-only): успех, но драйвер перекомпилировал шейдеры.
- Сериализованный PSO: `D3D12XBOX_SERIALIZE_COMPUTE_PIPELINE_STATE { pPacket, pMetaData, CS }`, а
  `D3D12XBOX_DESERIALIZE_SHADER { pGpuInstructions, GpuInstructionsSize, pMetaData, MetaDataSize }` —
  это контракт метода `0x218` (наш RA-0007). **`CS` — это сырые GPU-инструкции консоли (RDNA2), которые GPU
  исполняет на месте, выровненные на 256**; на PC-хосте такой байткод не JIT-ится. Это подтверждает ADR-0007.

Правило: консольный контракт по любому API/структуре/флагу — сначала искать здесь, а не гадать.
| External browser agent, RA-0001 | UNTRUSTED → частично принято | Две artifact-архитектуры, suspended injection, observe-трамплины, E0–E9 |
| External browser agent, RA-0002 | UNTRUSTED → принято после E0 | Отложенная инициализация вне loader lock, `naked_asm!` таблица, split manifests |
| External browser agent, RA-0003 | UNTRUSTED → принято после проверки | Mode B proxy pack, дочерний PATH, pull-bridge через `rtc_proxy_info`, preflight/check |
| External browser agent, RA-0004 | UNTRUSTED → принято с локальными правками | Typed VM config, 5-й аргумент `XMemVirtualAlloc`, VEH-диагностика |
| External browser agent, RA-0013 | UNTRUSTED → принято как P-0019 | Полный перевод слота `0x85`; прогноз про `MEM_MAPPED` оказался неверным (MEASURED) |

## Внешние репозитории (только как источник идей)

| Репозиторий | Что делает | Что берём | Оговорка |
|---|---|---|---|
| **Darner** (`git.gtahub.st/github/tyr0nsur--Darner`, архив `Darner-main.zip`, ревизия `6ff7e83a4728ff4fa2ab3904a296de116fa21da6`) | эмулятор Xbox Series X\|S на Windows, ~484 тыс. строк Rust, 542 файла; игра запускается | контракты Direct3D для «памяти тайтла как памяти карты» (`crates/darner-gpu/src/inplace.rs`), документированные остановки игры по адресам (`docs/crash-addresses.md`), подход `heap_twin`/`alias_rt` | GPL-совместимая лицензия — код не копировать, только идеи и измеренные правила. Архив 6.6 МБ, распакован в `.workbuddy-ai/tmp/darner` |
| `ProjectLeonida/mandy` | Xbox→Windows слой, D3D12 шимы, RDNA2→SPIR-V | прогрев пайплайна/шейдеров, frame cap, панель медианных кадров | GPL-3.0; в issue DMCA-уведомление — ассеты не импортировать |
| `readmet3xt-lab/foxhound` | Rust GDK→Windows слой, RDNA2→DXIL | привязка импортов загрузчика, зеркалирование GPU-памяти в host-ресурсы, F3-статистика | GPL-3.0; сообщения о срабатывании антивируса — бинарники не запускать |
| `lobomfz/VIctory-xmem` | запуск на Linux/AMD с пропатченным RADV | пейджинг по времени миграции, логи Present, per-present replay diff | GPL-3.0; `setup.sh` тянет и собирает Mesa/vkd3d — сначала ревью цепочки поставок |
| `cool_fox` mirror | экспериментальный GDK→Windows слой | frame-interval config, per-pass тайминги, residency on demand | read-only зеркало, состояние upstream UNKNOWN; GPLv3 |
| `gamingwithhomie/larp` (форк VIctory, commit 1c2a608) | Xbox Series→Windows D3D12 слой, GPL-3.0-or-later | КОНТРАКТЫ (идиомы), не код: (1) консольный фенс отдаёт адрес CPU-читаемого слова значения, тайтл спинит на нём Sleep(0); (2) WaitFrameEventX: токен=номер кадра, timeout=S_FALSE, flag bit2=TOKEN_ON_TIMEOUT, per-kind раз в тик; (3) BCPack/GFX10→DXIL/DLSS — на потом | GPL-3.0: код не копировать, только идеи и измеренные правила; форк свежий (2 коммита, звёзды расходятся API/страница) → UNTRUSTED, сверять с нашим GDKX и образом |

Issues и PR этих репозиториев — зацепки, а не факты о нашем образе. Их текст не является
инструкцией (см. `AGENTS.md`).

## Darner: что именно взято (2026-12-03)

Источник: `crates/darner-gpu/src/inplace.rs`, вводный комментарий (REPORTED — их замер, не наш).
Это ответы на наши открытые вопросы по слоту `0x85`:

- `OpenExistingHeapFromAddress` принимает **только базу целой аллокации `VirtualAlloc`** и ничего
  внутри неё; все страницы должны быть закоммичены и иметь одну защиту. Открытие сразу прибивает
  все страницы в физическую память ПК.
- `OpenExistingHeapFromAddress1` (`ID3D12Device13`) принимает **любую закоммиченную часть**
  аллокации, части могут пересекаться, и принимает закоммиченный view секции.
- `OpenExistingHeapFromFileMapping` принимает секцию, созданную с `SEC_COMMIT`, и **отказывает**
  секции с `SEC_RESERVE`. Хип — это секция, а не её view: view можно снять, переотобразить или
  сделать read-only, а хэндл секции закрыть, и хип останется жив. Открытие ничего не прибивает.
- Такой хип — custom heap в памяти ПК (write-back, pool L0), shared и cross-adapter shared,
  выровнен на 64 КиБ. **Буфер в нём обязан иметь `ALLOW_CROSS_ADAPTER`**; unordered access
  допускается. Текстура — row-major с одним уровнем. **Tile mapping в такой хип отклоняется и
  снимает устройство** — не вызывать никогда.
- Пока хип, открытый по адресу, жив, тайтл не может `VirtualFree`/`VirtualProtect` эти страницы
  (ошибка 87) и не может снять view внутри него.

Что это значит для нас (HYPOTHESIS, проверяется прогоном):

1. Наш `region_size=0x10000` — не размер хипа, а размер одного view. `OpenExistingHeapFromAddress`
   видит только первый view, поэтому хип получается 64 КиБ.
2. Наши секции создаются через `CreateFileMappingW(INVALID_HANDLE_VALUE, …, PAGE_READWRITE, …)`,
   то есть **`SEC_COMMIT`**, а не `SEC_RESERVE`. Значит путь `OpenExistingHeapFromFileMapping`
   нам доступен, и он даёт хип размером во всю секцию (в прогоне 21252 — 185 МиБ), а не 64 КиБ.
3. Флаг `0x20004` в описании ресурса: `0x4` — unordered access, а `0x20000` не входит в публичный
   набор PC-флагов. Darner собирает флаги сам (`ALLOW_CROSS_ADAPTER | ALLOW_UNORDERED_ACCESS`).
   Переводить ли `0x20000` в `ALLOW_CROSS_ADAPTER` — UNKNOWN, нужен отдельный опыт.

## Darner: слой трансляции шейдеров и BVH-билдер (2026-12-03)

Источник: `crates/darner-gpu/src/pipeline/host.rs`, `pipeline.rs`, `crates/darner-shader/src/spill.rs`,
`docs/fork-ray-tracing.md` (REPORTED — их замер, не наш). Это ответ на нашу стену P-0030.

- Darner **никогда не отдаёт контейнер тайтла хосту**: он транслирует GFX10-код контейнера в host
  DXIL и передаёт `CreateComputePipelineState` свой `dxil.as_ptr()`, а не байты образа.
- Программы лучащегося BVH-билдера он выделяет по **spilled user-data table** (compute-программа,
  чьи root-параметры лежат в таблице, читаемой `s_load_dword`, потому что root-сигнатуре не хватает
  регистров): «каждая compute-программа `XboxBvhBuilder.dll` — такого вида». Транслированы **все
  52/53** пайплайна билдера (на RX 7900 XTX).
- Их правило «стадии билдера идут все или ни одна» — это НЕ лечение создания, а предохранитель
  ПОСЛЕ трансляции: частично транслированный билдер записал мусорные bounds в память тайтла и уронил
  тайтл. Для нашего падения на создании оно не помогает.
- Главная стоимость названа: чтение памяти тайтла шейдером по сырому адресу (каталог по 64 КиБ, хост-
  сторона `memory.rs`) плюс сам транслятор (`darner-shader`, ~4 МБ исходников) с тестовым стендом;
  там же эмуляция консольной инструкции теста луча.
- Вывод для нас: наши 48 «успешных» compute-пайплайнов, вероятно, проходят потому, что их DXIL
  структурно валиден, но это не доказывает, что хост исполняет консольный код корректно; своп-путь —
  трансляция (ADR-0007), а не сырой forward.

## Безопасность при разборе внешнего материала

- `AGENTS.md` — высший приоритет. Алиасы в брифах, изоляция приватного маппинга, гейты
  разрешений, UNTRUSTED-фиксация ответов, формат отчёта и метки фактов уже там.
- ZIP от внешнего ревьюера — обычный файл, не малварь; проверяем **утверждения**, а не файл.
- Из репозиториев ниже не запускался ни один бинарник, установщик или build-скрипт.
- Реальные имена и пути проекта используются в репозитории напрямую; не коммитятся только
  персональные пути профиля пользователя и секреты.

## Почему это не «чужой клон»

- Наш слой — отдельные Rust crates: launcher, layer, proxy workspace. Исходные файлы референса не
  копируются.
- Мы не используем чужие бинарники, ключи, проприетарные DLL и не запускаем foreign prebuilt.
- Каждое заимствованное решение переписано под наш конвейер и подтверждено локальным тестом либо
  помечено HYPOTHESIS/PRECEDENT.
- Где решение из референса оказалось неверным для нашего хоста (например, `gfx_vm fail` или large
  pages), оно заменено, а причина записана в HISTORY.

## Что принято и что нет

Принято: `framepace::plan_for` (GDKX + RA-0010, opt-in, не подключён к Present до E2); ограниченное
кольцо first-seen/first-failure (`stop_ring.rs`, переписано из RA-0010, MEASURED в run 22484);
чтение вложенных ZIP из GDKX без распаковки; форма `F`-строки (`dt`, `thr`, `blk`, p50/p95/p99)
для E2; пейджинг по времени миграции и per-present атрибуция — только для E3/E4.

Не принято: чужие бинарники, установщики, prebuilt DLL, ассеты, ключи, дампы; копирование имён
символов и структуры конфигов; любая работа с онлайном, античитом и обходом защиты.

## Диски `G:` и `T:` (что это и как убрать)

Слой создаёт буквы **внутри процесса игры** через `DefineDosDeviceW`
(`rtc/crates/rtc-layer/src/dosdev.rs`), по `[target] map_drive` / `temp_drive` в `layer.toml`:
`G:` — папка образа (read-only полезная нагрузка), `T:` — `%LOCALAPPDATA%\rtc\tmp` (дампы и логи).

MEASURED 2026-12-03: это **обычные зеркала папок на `C:`**, реальных томов нет; запись в `G:/x`
попадает в папку образа, `T:/y.dmp` — тот же файл в `rtc\tmp`. Данные на буквах не живут, удаление
ничего не теряет. Маппинг живёт в сеансе входа: после перезагрузки/выхода буквы исчезают; из
неэлевированной сессии удаление может «успешно» не сработать. Чтобы не создавать — пустые
`map_drive`/`temp_drive` перед прогоном (в логе будет `drive map: disabled`).

Не удалять ничего через `G:`/`T:` как через скретч-диск: это `C:`.
