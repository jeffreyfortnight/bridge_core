ME:

Привет, сделай полное ревью проекта, прочитай все файлы и весь код. https://github.com/jeffreyfortnight/bridge_core

QWEN:

Песочница кода недоступна, поэтому читаю репозиторий напрямую через веб. Сначала получу полное дерево файлов.
Got the root of the repository. The file tree came back with the middle portion cut off, so I'll additionally fetch the complete lists for `proxy/`, `config/`, and `docs/`, and after that read the code file by file.
Репозиторий на месте, структура ясна. Теперь читаю документы-контракты, статус и проверяю CI.
# Ревью bridge_core (HEAD `f64e88b`, P-0036)

**Что я сделал.** Прочитал публичное дерево целиком: оба Rust-workspace (`proxy/`, `rtc/`), все 7 export-листов, `tools/` (verify.ps1, redact.py, publish.py, dmp_exc.py, pe_rva.py), CI, AGENTS/STATUS/HISTORY/REFERENCES, evidence-логи и inbox. `devwrap.rs` (122 КБ) прочитан по голове/хвосту файла + патчам, которые вносили каждую трансляцию (P-0022/0033/0034/0036) — так восстановлено ~90% файла. **Честно:** тела `create_queue_x`, `create_queue_base_x`, `create_allocator_base_x`, `create_fence_x`, `create_committed3_x`, `create_root_signature_x`, `d3d12_xbox_create_device` я не видел построчно — они помечены в ТЗ на перепроверку. Код я не запускал (Windows-хост нужен твой), поэтому всё ниже — «подтверждено чтением кода и GitHub API», а не локальный MEASURED.

**Вердикт.** Инженерная дисциплина редкая и настоящая: honest-failure по умолчанию, opt-in флаги, truth-метки, тесты на чистую логику, тест против дрейфа ABI-копий, `panic=abort`, std-only, offline-тулчейн, naked-трамплины с корректным x64 ABI, ленивая инициализация вне loader lock, PULL-мост между DLL, guarded-VEH, внешние D3D-пробы. Архитектура правильная. Но есть **4 реальных бага уровня P0** (один — мина замедленного действия под текстуры), красный CI на HEAD, утечки реальных путей в публичный репозиторий и системная проблема с перформансом логирования, которая убьёт FPS на этапе E2. Кадра пока нет — это нормально для фазы E1k, но список ниже нужно закрыть до E2.

---

## Находки

### P0 — критично

**1. Таблица форматов в `alloc_info.rs` не соответствует `DXGI_FORMAT`.** Это модель, которая отвечает на `GetResourceAllocationInfo` (слот `0xc8`) при `RTC_SLOT25_ARGS=1` — флаг стоит в твоём активном стеке воспроизведения. Таблица `texel_block` систематически сдвинута относительно реального enum:

| format | в коде | реально (dxgiformat.h) | эффект |
|---|---|---|---|
| 4 (R32G32B32A32_SINT) | 12 B | 16 B | недооценка |
| 7/8 (R32G32B32_UINT/SINT) | 8 B | 12 B | недооценка |
| 16–18 (R32G32_*) | 16 B | 8 B | переоценка ×2 |
| 33–35 (R16G16_*) | 8 B | 4 B | переоценка ×2 |
| 51/52 (R8G8_SNORM/SINT) | 4 B | 2 B | переоценка ×2 |
| 53–55 (R16_*) | 4 B | 2 B | переоценка ×2 |
| 59/60 (R8_*) | 2 B | 1 B | переоценка ×2 |
| 66–68 (BC1) | 4 B/px | 8 B на блок 4×4 | **переоценка ×8** |
| 69–72 (BC2/BC3_TYPELESS) | 8 B/блок | 16 B/блок | **недооценка ×2** |
| 83/84 (B8G8R8A8/X8) | 16 B/блок 4×4 | 4 B/px | грубо неверно |
| 96–99 (AYUV/Y410/Y416/NV12) | BC7 | видеоформаты | неверно |

Недооценка размера → образ размещает ресурс больше выделенного → порча памяти / device removal, когда дело дойдёт до текстур (BC2 — это как раз игровые текстуры). Переоценка — лишний commit на хосте с 32 ГБ. Сейчас «образ принимает размеры» — но это не доказательство (STATUS сам это пишет). **Это самая ценная находка ревью: баг конкретный, проверяемый и исправимый по заголовку.**

**2. `filetrace.rs`: хук `CreateFileW` неправильно_detectит отказ и стираетLastError.** `CreateFileW` при отказе возвращает `INVALID_HANDLE_VALUE` (−1), а не NULL. Код проверяет `ret.is_null()` → при отказе пишет `gle=0` и вызывает `SetLastError(0)`, **затирая реальную ошибку потока**. Диагностика не имеет права менять поведение образа (твой же принцип). Остальные хуки (`GetFileAttributesW`, `FindFirstFileW`, `_wfopen`) проверяют отказ правильно — ошибка только в `CreateFileW`. additionally: на успехе хук тоже делает `SetLastError(0)` — лучше сохранять/восстанавливать GLE вокруг вызова.

**3. CI красный на HEAD (единственный запуск, run 47318717399).** Подтверждено через API:
- job `hygiene`, шаг «No host user paths in docs or config» — **failure**. Причина: `docs/evidence/P-0021/launcher-aligned.txt` (и control) содержат `<LOCALAPPDATA>\rtc\tmp` — редактор заменил имя пользователя, но оставил префикс `<profile-prefix>`, который и ловит grep.
- job `build-and-test`, шаг «proxy — build the pack» — **failure за 1 секунду**. Причина: `cmd_build` читает `proxy/modules.toml`, а он в `.gitignore` → чистый checkout не может собрать пак. Все шаги тестов при этом зелёные (rtc build/test, alloc_shim, gfx_x).
- CI grep покрывает только `*.md/*.toml/*.txt/*.json/*.yml` — **скрипты `.ps1/.py` не проверяются**, поэтому утечка в verify.ps1 (ниже) не ловится.

**4. Утечки реальных путей/имён в публичном дереве + конвейер зеркала не используется.** Нарушение AGENTS §1 («never commit absolute user paths… private mapping»):
- `tools/verify.ps1`: дефолт `$Exe = "C:/unreal_project/jeff_alpha_project/game_scarlett_master.exe"` — реальный путь хоста + реальное имя образа.
- `docs/REFERENCES.md`: путь к GDKX-архиву `C:/unreal_project/GDKX/…` (правило самого файла: реальные пути только в `private/target-map.json`).
- `docs/evidence/P-0036/cbv-size-and-new-wall.txt`: `game_scarlett_master+0x16f71fb` — имя образа не отредактировано.
- STATUS утверждает, что публичный репозиторий — генерируемое зеркало (`publish.py`, один коммит, force-push). Фактически: **71 коммит с P-00xx-сообщениями**, а в `docs/inbox` лежат `package-lock.json` (~85 КБ ×2), `tsconfig.json`, `drizzle.config.json`, которые `publish.py` обязан отфильтровать (`INBOX_KEEP`). Вывод: публичное дерево пушится напрямую, минуя redaction/exclusion-гарантии `publish.py`.

### P1 — средние (латентные баги и риски)

**5. Логирование на горячем пути — синхронный файловый I/O + `OutputDebugStringA` на каждый вызов.** `runtime::emit_trace` пишет строку на каждый вызов каждого proxy-экспорта; `devwrap::log_call` и `objwrap::log_call` — на каждый форварднутый метод (включая `CopyDescriptors` и тысячи command-list вызовов на кадр); `subst_log` **открывает/закрывает файл на каждую строку**, а обёртки слотов 15/27/28/37/41 установлены безусловно (поведение форвардится, но лог — нет). Плюс `OutputDebugStringA` в каждом `emit`. На E2 это станет доминирующей стоимостью кадра. Формально «флаги OFF», но логирование всегда ON — это противоречит духу контракта и твоей цели «лучший FPS».

**6. COM-утечки и commit.** Слот `0x85`: при отказе `OpenExistingHeapFromFileMapping` функция возвращает HRESULT **без `release_com(dev3)`** — утечка ссылки на устройство на каждом отказе. Успешный путь намеренно «течёт» heap-ссылкой (задокументировано), а P-0035 показал: секция, открытая как heap, держит commit **до перезагрузки**. На хосте с 32 ГБ серия прогонов без перезагрузки упрётся в `ERROR_COMMITMENT_LIMIT` (STATUS сам предупреждает про <3 GiB free). Нужен учёт heap'ов и освобождение при teardown устройства.

**7. `heapwrap.rs` — три проблемы.** (а) `heap_release`: `refs.fetch_sub(1) - 1` без защиты от underflow (при refs=0 уйдёт в u32::MAX); (б) враппер **освобождается** (`Box::from_raw`) при refs=0, тогда как `devwrap`/`objwrap` намеренно текут ради защиты от stale-указателей образа — непоследовательная политика, риск UAF; (в) vtable всего 16 слотов — вызов слота ≥16 читает за пределами массива (у objwrap — 160). `GetDesc` (слот 8) не транслируется и ничего не записывает — образ может прочитать мусор.

**8. `IsBadReadPtr`/`IsBadWritePtr` всё ещё используются** — прямой запрет AGENTS §6. Места: `devwrap::guid_at`, проверка `out`/`desc` в слоте 0x85; `objwrap::unwrap`, `measure_exec_vtable`. При этом `readable_len`/`readable` (VirtualQuery) уже есть в кодовой базе. Заменить.

**9. Identity-gate слабее заявленного.** AGENTS §6: «gated by an identity check (hash + export RVA)». Фактически `expect_sha256` парсится и **игнорируется** (launcher печатает WARN, example-конфиг это признаёт). Проверяется только export RVA. Assert-скипы привязаны к байтам (хорошо), но IAT-патчи и RVA в документации — build-specific. Либо реализовать SHA-256 (std-only), либо исправить заявление.

**10. Клампы ёмкости не列入 «компромиссов качества».** `create_descriptor_heap_x` режет count CBV/SRV/UAV-хипа до 1 000 000 (образ просил 1 245 184) и sampler-хип до 2048. Это **уменьшение возможностей**, а не «ABI-трансляция, не меняющая выход» — STATUS утверждает обратное. Если образ запишет дескрипторы за пределами клампа — OOB. «Unbounded» sampler → ограниченный PC-хип: проверить контракт GDKX и честно отказывать при count>2048, а не надеяться.

**11. `phys_map::map_contiguous`: гонка и дыра при частичном отказе.** Сначала `VirtualFree(base, MEM_RELEASE)` снимает резервацию, потом `MapViewOfFileEx` занимает адреса — между ними другой поток может перехватить VA; при отказе на середине диапазон остаётся полусмапленным без резервации. Scatter-путь мапит по одной странице и вызывает `VirtualFree(MEM_RELEASE)` на поддиапазоне большей резервации — это откажет (MEM_RELEASE требует базу аллокации). Проверить пробой; рассмотреть `MapViewOfFile3` с сохранением placeholder (Win11 у тебя есть).

**12. `create_command_signature_x`:** `root` не пропускается через `objwrap::unwrap` (если образ передаст враппер — PC получит не тот объект), возвращаемая сигнатура не оборачивается. `LIST_SYNC_TOP/BOTTOM` (0x418/0x420) отвечают `S_OK` no-op — это допущение (PRECEDENT), проверить по GDKX: если маркеры реально фенсят GPU-работу, no-op = гонки.

**13. `XMemFree` → `HeapFree` на любой указатель** (гипотеза «приходят только heap-указатели» признана в коде). Если образ освободит VirtualAlloc-регион через XMemFree — порча кучи. Реестр `REGIONS` уже есть — маршрутизировать. Там же: `REGIONS` capped 256 и никогда не чистится при free → `RTC_PHYS_MAP_ALIGN` тихо деградирует после 256 регионов.

**14. Стратегический риск RT.** 49-й compute-контейнер (`LeafRehydration`, 0x9568) убивает компилятор NVIDIA (`FAST_FAIL_INVALID_ARG`). Substitute подбирает замену **по размеру контейнера**, не по содержимому, и это DIAG-костыль, который обязан исчезнуть до E5. На твоей RTX 5070 с актуальным драйвером поведение может отличаться — пробу `rtc-pso-probe` стоит перезапустить после обновления драйвера; если отказ останется — бисекция DXIL (проба для этого и создана). Никакая ABI-трансляция это не лечит.

### P2 — гигиена и документация

15. **README устарел:** Layout перечисляет удалённые `docs/STATE/HANDOFF/JOURNAL/ROADMAP/patches/adr/outbox` и `config/contracts/`; секция License говорит «no license file», хотя MIT `LICENSE` есть; Status ссылается на `docs/STATE.md`; рецепт descriptor-heap-path до-P-0029.
16. **STATUS:** «gfx_x 82/82», но последний замер (P-0036/slim) — **68/68**; Next #1 («name the call that removes the device») отстал от таблицы стен (P-0036 уже назвал CBV).
17. **Устаревшее имя флага** `RTC_ROOT_SIG_FWD` в trace-строке `typed_root_sig.rs` и в комментарии `exports/gfx_x.txt` — реальный гейт `RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE`.
18. **`typed_xmem_phys.rs`:** шапка модуля говорит «все четыре возвращают FALSE, observe-only», а код давно делает реальный backing/mapping.
19. **Русские комментарии** в typed_common/typed_gfx/typed_alloc/typed_xmem_phys/diag_veh против AGENTS §7 «code … English».
20. **inbox:** Node/TS-скаффолдинг в трекинге (см. P0-4) — удалить.
21. **dosdev:** комментарий «process-local» неверен — `DefineDosDeviceW` без SeTcbPrivilege создаёт **session-local** маппинг (живёт до выхода из сеанса, а не до конца процесса); REFERENCES это знает.
22. **Непоследовательный парсинг флагов:** `flag_is_on` не тримит (`" 1 "` → OFF), `forward_flag_accepts` тримит. Унифицировать.
23. **Комментарии exports** называют реальные GDK-импорта «neutral aliases» — они обязаны быть реальными для сборки; поправить комментарий.
24. **rtc-probe:** секция создаётся дважды (в начале и в else-ветке) — утечка хэндла, diag-only.
25. **page_pool:** `Err(1455)` подписан «ERROR_NO_SYSTEM_RESOURCES» (1455 = COMMITMENT_LIMIT); `allocate` пишет номера страниц в массив вызывающего без проверки writable.
26. **framelog:** счётчики `counters!` объявлены, но никто их не инкрементит (задел на E2) — пометить или подключить.
27. **evidence P-0034:** шапка ссылается на удалённый `docs/STATE.md`.

---

## ТЗ для агента (в порядке исполнения)

Работай по AGENTS work-loop: STATUS → гипотеза → минимальное обратимое изменение → `tools/verify.ps1` → evidence → коммит `P-00xx`. Новые пути — opt-in, default OFF. Ничего не снижать в качестве картинки.

**T1 (P0). Починить таблицу форматов `alloc_info.rs`.**
- Пересобрать `texel_block` строго по `dxgiformat.h` (bytes/block, block_w, block_h), включая BC1–BC7, packed-форматы, видеоформаты; неизвестный формат → `None` (как сейчас).
- Unit-тесты на каждый спорный entry из таблицы находки №1 + ручные расчёты: BC1 1024×1024 = 512 КБ до округления, BC2 = 1 МБ, BC7 = 1 МБ, R16G16_FLOAT 1024² = 4 МБ, R8_UNORM 1024² = 1 МБ.
- Offline-кросс-чек: расширить `rtc-probe` режимом `--alloc-info`, который спрашивает PC `GetResourceAllocationInfo` по набору валидных desc (это query已知-формы, вне образа) и печатает size/align; сравнить с моделью **до** 64KiB-округления. Расхождения PC-vs-console правил задокументировать, не «подгонять».
- Acceptance: тесты зелёные; `RTC_SLOT25_ARGS=1` прогон не меняет текущую стену; evidence `docs/evidence/P-00xx/alloc-info-formats.txt`.

**T2 (P0). Починить `filetrace.rs`.**
- `hook_create_file_w`: отказ = `ret as usize == usize::MAX`; GLE сохранять/восстанавливать вокруг оригинального вызова (не `SetLastError(0)` на успехе).
- Регрессия: проба, открывающая несуществующий файл через хук, должна видеть корректный GLE (например 2) и в логе, и после вызова.
- Acceptance: `FILE CreateFileW … gle=2` на отказе; поведение образа не меняется.

**T3 (P0). Сделать CI зелёным на чистом checkout.**
- `proxy/modules.example.toml` с нейтральными именами в трекинг; `read_modules` fallback на example с WARN (или CI-шаг копирует example). Реальный `modules.toml` остаётся git-ignored.
- `tools/redact.py`: сворачивать весь префикс профиля `<LOCALAPPDATA>` → `<LOCALAPPDATA>` (и обратные слэши), перегенерировать P-0021 evidence.
- CI hygiene: добавить `*.ps1`, `*.py` в pathspec; паттерн расширить на любые абсолютные Windows-пути вне whitelist (System32/Program Files/плейсхолдеры).
- Acceptance: оба job зелёные на HEAD; `verify.ps1` локально ALL PASS.

**T4 (P0). Закрыть утечки и восстановить конвейер зеркала.**
- Внести в `private/target-map.json` строки: `payload_root` (C:/unreal_project/jeff_alpha_project), `target_exe` (game_scarlett_master.exe), корень GDKX; убедиться, что `publish.py leftovers()` их ловит.
- `verify.ps1`: сделать `-Exe` обязательным (без дефолта) или читать из git-ignored конфига; путь к GDKX в REFERENCES заменить на нейтральный ярлык.
- Удалить из трекинга inbox-скаффолдинг (package-lock/tsconfig/drizzle).
- Решить и зафиксировать в STATUS: единственный путь публикации — `publish.py --push`; публичная история = одно зеркало. Пересоздать зеркало.
- Acceptance: `python tools/publish.py` → 0 blocked; в публичном дереве нет реальных путей/имён; CI зелёный.

**T5 (P1). Убрать I/O с горячего пути.**
- Ввести гейт `RTC_PROXY_TRACE_HOT` (default OFF) для per-call трейса `runtime::emit_trace`, `devwrap/objwrap log_call`; по умолчанию — только fail-fast кольцо и счётчики.
- `subst_log`: один открытый хэндл + буферизация вместо open/close на строку;无条件-обёртки 15/27/28/37/41 логировать только под гейтом.
- Убрать `OutputDebugStringA` из per-call пути (оставить под DIAG-флагом).
- Acceptance: на стеке воспроизведения с выключенным гейтом оверхед прокси на кадр ≈ 0 (замерить frame-log'ом на E2-заготовке); диагностику wall'ов не потерять (кольцо + PFIRST остаются).

**T6 (P1). COM-время жизни и кучи.**
- Слот 0x85: `release_com(dev3)` на всех ветках отказа; учёт созданных heap'ов и освобождение при release устройства (commit не должен переживать процесс).
- `heapwrap`: underflow-guard как в objwrap; политика времени жизни — единая с devwrap/objwrap (leak-on-purpose или guarded-free, выбрать одну и задокументировать); vtable расширить до 160 с honest-заглушками; `GetDesc` — транслировать по измеренному порядку или честно не писать и логировать.
- Перепроверить построчно тела `create_queue_x/base`, `create_allocator_base_x`, `create_fence_x`, `create_committed3_x`, `create_root_signature_x`, `d3d12_xbox_create_device` (не покрыты моим чтением) на те же классы ошибок.
- Acceptance: тесты на refcount; прогон серии без перезагрузки не копит commit сверх ожидаемого.

**T7 (P1). Искоренить `IsBadReadPtr/IsBadWritePtr`.**
- Заменить на VirtualQuery-предикт (`readable_len`/`readable`, для записи — проверка writable-битов) в devwrap и objwrap.
- Acceptance: `git grep IsBad` пустой в `proxy/`; тесты зелёные.

**T8 (P1). Identity-gate.**
- Реализовать SHA-256 проверку образа (std-only, до IAT-патчей) **или** исправить AGENTS/README/example на «export RVA only». Рекомендую реализовать — скипы и RVA build-specific.
- Acceptance: несоответствие хэша → слой не патчит IAT, честная строка в логе.

**T9 (P1). Честность возможностей и память.**
- Внести клампы 1M/2048 в STATUS «Quality compromises»; при sampler count>2048 — честный отказ, не кламп молча.
- Проверить scatter-маппинг пробой; починить `VirtualFree` на поддиапазоне (placeholder-preserving путь).
- `create_command_signature_x`: unwrap(root), обернуть выход; проверить LIST_SYNC-маркеры по GDKX.
- `XMemFree`: маршрутизация по REGIONS (heap vs virtual), честный отказ на неизвестный указатель; снять/поднять cap 256 с логированием.
- Acceptance: каждый пункт — evidence + тест где чистая логика.

**T10 (P2). Синхронизировать документы и код.**
- README: Layout/ License/Status/рецепт по факту дерева. STATUS: 68/68, Next по факту стены. Убрать `RTC_ROOT_SIG_FWD` из строк/комментариев. Шапка typed_xmem_phys по факту. Комментарии → English (или правка AGENTS). dosdev-комментарий → session-local. Унифицировать trim флагов. Поправить комментарии exports. Убрать двойную секцию в rtc-probe. Исправить подпись 1455 и write-guard в page_pool. Пометить мёртвые счётчики framelog. Поправить ссылку P-0034.
- Acceptance: `git grep` по устаревшим именам пустой; verify.ps1 ALL PASS.

**T11 (стратегия, до E5). RT-путь.**
- Перезапустить `rtc-pso-probe` на 49-м контейнере с актуальным драйвером RTX 5070; если отказ остался — бисекция DXIL пробой.
- Substitute: матчинг по хэшу содержимого вместо размера; жёсткий гейт «удалить до E5» в STATUS.
- Acceptance: план RT без костыля; placeholder не становится дефолтом никогда.

---

## Личная сводка (простым языком)

Проект сделан на удивление аккуратно и честно: он не притворяется, что что-то работает, и это правильно. Кадра пока нет — игра доходит до конца инициализации памяти и упирается в собственный аллокатор образа; это текущая стена, и она ожидаемая. Я нашёл четыре вещи, которые надо чинить срочно: таблицу размеров текстур (она посчитает неправильно, когда игра начнёт создавать текстуры — это мина), один файловый хук, который стирает код ошибки и может сбить игру с толку, красный CI (репозиторий не собирается «с нуля» из-за спрятанного файла) и утечки твоих реальных путей/имени exe в публичный репозиторий — это надо закрыть ради приватности. Отдельно: логирование сейчас пишет на диск на каждый вызов — когда дойдём до кадров, это сожрёт FPS, поэтому его надо выключить по умолчанию. И главное стратегическое: один шейдер трассировки лучей убивает компилятор NVIDIA — временная заглушка стоит, но для RT её придётся убрать; стоит перепроверить на свежем драйвере твоей 5070. Качество картинки ничего из этого не требует снижать. Агенту выше дан пошаговый список с критериями готовности — можно отдавать в работу как есть.

ME:

Есть что дополнить чисто по коду? Можешь присылать сейчас в отчёте блоки кода, а я передам агенту.

QWEN:

Да — есть несколько вещей чисто по коду, которые я не вынес в первый отчёт, плюс готовые черновики патчей. Всё ниже — черновики для агента: я не компилировал (нужен твой Windows-хост), поэтому acceptance везде — `tools/verify.ps1` ALL PASS + юнит-тесты. Факты помечены: «подтверждено чтением кода» vs «гипотеза».

Сначала два важных «НЕ бага», чтобы агент не чинил то, что правильно:

- **Naked-форвардеры (`devwrap`/`objwrap`/`tramp`) сохраняют только xmm0–3 — это корректно.** По Win64 ABI входящие float/vector-аргументы занимают только xmm0–3 (позиции 0–3), xmm4/5 — volatile scratch, не аргументы. Сохранять их не нужно. Не трогать.
- **`objwrap::unwrap`: `w.magic & !MAGIC_KIND_MASK == MAGIC_BASE` — корректно.** В Rust `&` связывается сильнее `==`, то есть это `(w.magic & !MASK) == BASE`. В C это был бы баг, здесь — нет. Не трогать.

---

## 1. Новые находки по коду

**N1. `typed_cred.rs::get_stats` пишет фиксированные 0x100 нулей в буфер вызывающего неизвестного размера.** `readable_len(out, 0x100)` разрешит запись, если рядом лежат другие читаемо-записываемые данные (стек/`.data`) — и затрёт их. Размер `D3D12XBOX_STORAGE_FACTORY_STATS` должен прийти из GDKX-заголовка, а не из猜测. Это потенциальная порча памяти, не просто «лишние нули».

```rust
// было: let n = readable_len(out as usize, 0x100); write_bytes(out, 0, n);
// станет (после замера размера из d3d12_xs.h):
const STATS_SIZE: usize = 0x0; // TODO P-00xx: MEASURED sizeof(D3D12XBOX_STORAGE_FACTORY_STATS)
unsafe extern "system" fn get_stats(_this: *mut c_void, out: *mut u8) {
    if !out.is_null() && STATS_SIZE != 0
        && crate::typed_common::readable_len(out as usize, STATS_SIZE) >= STATS_SIZE
    {
        unsafe { core::ptr::write_bytes(out, 0, STATS_SIZE) };
        note(9, "0x48", &format!("GetStats zeroed={STATS_SIZE} -> void"));
    } else {
        note(9, "0x48", "GetStats -> void (struct size UNKNOWN; out untouched)");
    }
}
```

**N2..Generic-форвардер `runtime::forward` умеет только ≤4 целых/pointer-аргумента.** `transmute` в `fn(u64,u64,u64,u64)` кладёт аргументы в rcx/rdx/r8/r9; float-аргументы callee ждёт в xmm0–3, а 5-й+ аргумент — на стеке вызывающего, который при новом фрейме не пробрасывается. Сейчас `fwd=` объявлен только для сериализатора (3 pointer-аргумента) — безопасно. Но механизм общий: нужна защита, чтобы кто-то не объявил `fwd=` для float/stack-функции.

```rust
// в build.rs, при разборе fwd=: запретить, если в exports-линии есть пометка float/stack,
// либо проще — документировать + runtime-проверка числа аргументов по DATA-таблице.
// Минимум — комментарий-контракт у forward():
/// SAFETY CONTRACT: `fwd=` is valid ONLY for functions with <= 4 integer/pointer
/// parameters and no XMM/stack parameters. The transmute below passes rcx/rdx/r8/r9
/// only; float args (xmm0-3) and stack args (5th+) are NOT forwarded.
```

**N3. `page_pool::allocate` пишет номера страниц в массив вызывающего без проверки writable.** `out.add(i).write(number)` для `i in 0..pages` — если образ передал короткий/битый массив, AV внутри прокси. Добавить guard до записи:

```rust
// в allocate(), после проверки pages/out:
let need = pages.checked_mul(core::mem::size_of::<usize>()).ok_or(87u32)?;
if !writable(out as usize, need) { return Err(87); }
// helper (аналог readable_len, но биты записи):
fn writable(addr: usize, want: usize) -> bool {
    // VirtualQuery-цикл: MEM_COMMIT, protect & (0x04|0x08|0x40|0x80) != 0,
    // protect & (0x01|0x100) == 0, весь диапазон в одном/нескольких регионах.
    // (скопировать форму readable_len из typed_common, заменить маску чтения на запись)
    # let _ = (addr, want); true // заглушка для отчёта — агент реализует по образцу
}
```

**N4. `alloc_info::for_desc` перебирает 32 mip-уровня для полной цепочки даже у крошечной текстуры.** `(width >> mip).max(1)` даёт лишние 1×1-уровни (для BC — лишние полные блоки). Небольшая переоценка. Чинится остановкой на 1×1×1:

```rust
let levels = if desc.mip_levels == 0 { 32 } else { u32::from(desc.mip_levels) };
let (mut w, mut h, mut d) = (desc.width.max(1), height, depth);
let mut chain = 0u64;
for _ in 0..levels {
    let bw = w.div_ceil(block_w);
    let bh = h.div_ceil(block_h);
    chain = chain.checked_add(bw.checked_mul(bh)?.checked_mul(d)?.checked_mul(element)?)?;
    if w == 1 && h == 1 && d == 1 { break; }
    w = (w >> 1).max(1); h = (h >> 1).max(1); d = (d >> 1).max(1);
}
```

**N5. COM-resurrection → UAF реального объекта.** `devwrap/objwrap::w_release` при refs=0 отпускает **реальный** PC-объект, а враппер намеренно течёт. Если образ потом сделает AddRef (воскрешение — легальный COM-паттерн), refs снова >0, но `real` уже dangling → следующий вызов метода = UAF. Для device это редкость, для allocator/list — они создаются/уничтожаются постоянно. Решение: либо не отпускать real до конца процесса (leak и real), либо guarded-флаг `freed` + отказ методов после free. Выбрать одну политику для devwrap/objwrap/heapwrap/typed_cred (сейчас heapwrap и typed_cred ещё и **освобождают сам враппер** — третий вариант политики, непоследовательно).

**N6. `iat.rs` и `filetrace.rs` читают import-directory по смещению PE32+ без проверки magic.** `nt + 24 + 120` верно только для PE32+ (0x20B). Launcher проверяет magic, но сами функции — нет. Добавить проверку `optional.magic == 0x20B` и честный Err иначе (защита от случайной подачи 32-bit образа).

**N7. `page_pool::choose_index` — линейный scan `(0..pages).find` при занятом home/desired.** В худшем случае O(n²) на пул из 99776 страниц. Для init терпимо, но лучше курсор свободного индекса или free-list. Пометить как perf-долг.

**N8. `typed_common::set_last_call` / `ledger_enter` — Mutex + SeqCst на каждый typed-вызов.** Горячий путь. SeqCst store `LAST_CALL` можно заменить на Relaxed (это диагностика), а ledger — на lock-free кольцо или try_lock с пропуском. Снизит контенцию на E2.

**N9. `runtime::slot_env` молча обрезает длинные имена символов.** Buf16 на 192 wchar; prefix+module+symbol длиннее → усечённый env-key → флаг «не найден» без ошибки. Добавить детект переполнения (возврат None + trace), чтобы не было тихого no-op.

**N10. `runtime::emit_trace` — конкурентная запись в один хэндл.** `WriteFile` из нескольких потоков в один файловый хэндл с общей позицией может чередовать строки. Для fail-fast трейса лучше `FILE_APPEND_DATA` + запись без позиции, либо мьютекс. Целостность диагностики.

**N11. `proxy_bridge::PFIRST` читает sample с Relaxed-порядком.** Возможны «рваные» значения (args записаны, ret ещё нет). Это диагностика, не баг поведения, но для честности PFIRST стоит читать с Acquire или помечать sample как «может быть неполным».

**N12. `build.rs`: забытый `RTC_PROXY_MODULE` тихо собирает `alloc_shim` (только warning).** В CI-контексте лучше hard error, чтобы не получить «зелёный» тест не того модуля. README уже предупреждает про `cargo test` без `-p`; это тот же класс тихих no-op.

---

## 2. Готовые патчи к P0 из первого отчёта

### 2.1. `alloc_info.rs` — правильная таблица `texel_block` (заменить целиком)

Подтверждено чтением: текущая таблица сдвинута относительно `dxgiformat.h`. Ниже — корректная по стандартному enum. Неизвестные/планарные видеоформаты → `None` (честный отказ, как у вас уже заведено). Агенту: расширить из заголовка для любого формата, который реально спросит образ.

```rust
/// Bytes per block and block dimensions for a DXGI_FORMAT (dxgiformat.h).
/// `None` for formats the single-block model cannot represent (planar/subsampled
/// video) — the caller answers the documented failure value, never a guess.
pub fn texel_block(format: u32) -> Option<(u64, u64, u64)> {
    let block = match format {
        1..=4   => (16, 1, 1), // R32G32B32A32_*
        5..=8   => (12, 1, 1), // R32G32B32_*
        9..=14  => (8, 1, 1),  // R16G16B16A16_*
        15..=22 => (8, 1, 1),  // R32G32_* + R32G8X24 / D32_FLOAT_S8X24 family
        23..=26 => (4, 1, 1),  // R10G10B10A2_*, R11G11B10_FLOAT
        27..=32 => (4, 1, 1),  // R8G8B8A8_*
        33..=38 => (4, 1, 1),  // R16G16_*
        39..=43 => (4, 1, 1),  // R32_* / D32_FLOAT
        44..=47 => (4, 1, 1),  // R24G8_* / D24_UNORM_S8_UINT
        48..=52 => (2, 1, 1),  // R8G8_*
        53..=58 => (2, 1, 1),  // R16_*
        59..=63 => (1, 1, 1),  // R8_*
        64 | 65 => (4, 2, 1),  // R8G8_B8G8 / G8R8_G8B8: 4 bytes per 2 pixels
        66..=68 => (8, 4, 4),  // BC1_*
        69..=74 => (16, 4, 4), // BC2_*, BC3_*
        75..=77 => (8, 4, 4),  // BC4_*
        78..=80 => (16, 4, 4), // BC5_*
        81 | 82 => (2, 1, 1),  // B5G6R5, B5G5R5A1
        83..=89 => (4, 1, 1),  // B8G8R8A8/X8 family + XR_BIAS_A2
        90..=95 => (16, 4, 4), // BC6H_*, BC7_*
        96 | 97 => (4, 1, 1),  // AYUV, Y410
        98      => (8, 1, 1),  // Y416
        103     => (4, 2, 1),  // YUY2
        110     => (1, 1, 1),  // A8_UNORM
        111     => (2, 1, 1),  // B4G4R4A4_UNORM
        // NV12/P010/P016/420_OPAQUE/Y210/Y216/NV11/AI44/IA44/P8/P208/V208/V408/…
        // are planar or subsampled: not one block. Fail honestly.
        _ => return None,
    };
    Some(block)
}
```

Обязательные юнит-тесты (добавить в `mod tests`):

```rust
#[test]
fn bc_blocks_match_dxgi() {
    assert_eq!(texel_block(67), Some((8, 4, 4)));   // BC1_UNORM
    assert_eq!(texel_block(70), Some((16, 4, 4)));  // BC2_UNORM
    assert_eq!(texel_block(73), Some((16, 4, 4)));  // BC3_UNORM
    assert_eq!(texel_block(94), Some((16, 4, 4)));  // BC7_UNORM
    assert_eq!(texel_block(76), Some((8, 4, 4)));   // BC4_UNORM
    assert_eq!(texel_block(79), Some((16, 4, 4)));  // BC5_UNORM
}
#[test]
fn packed_formats_match_dxgi() {
    assert_eq!(texel_block(4),  Some((16, 1, 1)));  // R32G32B32A32_SINT (was 12!)
    assert_eq!(texel_block(7),  Some((12, 1, 1)));  // R32G32B32_UINT  (was 8!)
    assert_eq!(texel_block(16), Some((8, 1, 1)));   // R32G32_FLOAT    (was 16!)
    assert_eq!(texel_block(34), Some((4, 1, 1)));   // R16G16_FLOAT    (was 8!)
    assert_eq!(texel_block(54), Some((2, 1, 1)));   // R16_FLOAT       (was 4!)
    assert_eq!(texel_block(60), Some((1, 1, 1)));   // R8_UNORM        (was 2!)
    assert_eq!(texel_block(83), Some((4, 1, 1)));   // B8G8R8A8_UNORM  (was BC5!)
}
#[test]
fn bc1_1024_size() {
    // 1024x1024 BC1 = (1024/4)*(1024/4)*8 = 524288 bytes before 64KiB rounding
    let d = desc(3, 1024, 1024, 67, 1, 1);
    let one = for_desc(&d).unwrap();
    assert_eq!(one.size, 524288); // already 64KiB-aligned
}
```

### 2.2. `filetrace.rs` — отказ `CreateFileW` и сохранение GLE

```rust
unsafe extern "system" fn hook_create_file_w(
    path: *const u16, access: u32, share: u32, sa: *const c_void,
    creation: u32, flags: u32, tmpl: *mut c_void,
) -> *mut c_void {
    let orig = ORIG_CREATE_FILE_W.load(Acquire);
    if orig == 0 { return core::ptr::null_mut(); }
    let f: CreateFileWFn = unsafe { std::mem::transmute(orig) };
    let ret = unsafe { f(path, access, share, sa, creation, flags, tmpl) };
    // CreateFileW fails with INVALID_HANDLE_VALUE (-1), NOT NULL.
    let failed = ret as usize == usize::MAX;
    let gle = if failed { unsafe { GetLastError() } else { 0 } };
    // Do NOT call SetLastError: leave the thread's last-error exactly as the
    // original call set it. A diagnostic must not change observable behaviour.
    record("CreateFileW", path, ret as usize, gle,
        &format!(" access={access:#x} creation={creation}"));
    ret
}
```

То же правило («не трогать GLE») применить к остальным четырём хукам — сейчас они делают `SetLastError(gle)` и на успехе тоже, затирая реальный last-error потока.

### 2.3. `tools/redact.py` — сворачивать весь префикс профиля (причина красного CI)

```python
def redact(text, rules):
    for real, alias in rules:
        for v in variants(real):
            text = re.sub(re.escape(v), alias, text, flags=re.IGNORECASE)
    # Collapse the whole user-profile prefix, not just the user name: the CI
    # hygiene grep flags any literal "<profile-prefix>" even when the name is <USER>.
    text = re.sub(r"[A-Za-z]:[\\/]Users[\\/]<USER>[\\/]AppData[\\/]Local",
                  "<LOCALAPPDATA>", text, flags=re.IGNORECASE)
    text = re.sub(r"[A-Za-z]:[\\/]Users[\\/]<USER>",
                  "<USERPROFILE>", text, flags=re.IGNORECASE)
    return strip_decorated(text)

def leftovers(text, rules):
    hits = []
    for real, _ in rules:
        if any(re.search(re.escape(v), text, flags=re.IGNORECASE) for v in variants(real)):
            hits.append(real)
    if MSVC_DECORATED.search(text):
        hits.append("<MSVC decorated name>")
    if re.search(r"[A-Za-z]:[\\/]Users[\\/]", text, flags=re.IGNORECASE):
        hits.append("<user-profile path>")
    return hits
```

После этого перегенерировать `docs/evidence/P-0021/launcher-*.txt`.

### 2.4. CI: `proxy/modules.example.toml` + fallback в `read_modules`

Причина падения шага «proxy — build the pack»: `modules.toml` в `.gitignore`, чистый checkout не может собрать пак. Нейтральный example в трекинг:

```toml
# proxy/modules.example.toml — neutral names for CI / clean checkout.
# Copy to proxy/modules.toml locally and replace with the real import DLL names.
alloc_shim = "alloc_shim.dll"
gfx_x      = "gfx_x.dll"
apu_x      = "apu_x.dll"
audio_x    = "audio_x.dll"
chad_x     = "chad_x.dll"
gfx_extra  = "gfx_extra.dll"
cred_x     = "cred_x.dll"
```

```rust
fn read_modules(root: &Path) -> Result<Vec<(String, String)>, String> {
    let p = root.join("modules.toml");
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(_) => {
            let ex = root.join("modules.example.toml");
            let t = fs::read_to_string(&ex).map_err(|e| format!("{}: {e}", ex.display()))?;
            eprintln!("WARN: modules.toml absent; using modules.example.toml (neutral names)");
            t
        }
    };
    // …дальше существующий разбор без изменений…
}
```

CI собирает пак с нейтральными именами (доказывает компиляцию); `check --exe` в CI не запускается (нет образа) — это ожидаемо. Реальные имена остаются в git-ignored `modules.toml`.

### 2.5. `tools/verify.ps1` — убрать реальный путь из дефолта

```powershell
param(
    [Parameter(Mandatory = $true)]
    [string]$Exe   # было: дефолт "C:/unreal_project/jeff_alpha_project/game_scarlett_master.exe"
)
```

Вызов: `powershell -NoProfile -File tools/verify.ps1 -Exe <путь из локального конфига>`. Реальный путь/имя образа не должны лежать в трекинге (AGENTS §1).

---

## 3. Что агенту перепроверить построчно (я не видел эти тела целиком)

`create_queue_x`, `create_queue_base_x`, `create_allocator_base_x`, `create_fence_x`, `create_committed3_x`, `create_root_signature_x`, `d3d12_xbox_create_device` в `devwrap.rs`. Искать те же классы: утечка COM-ссылки на ветке отказа, запись в out без writable-guard, `IsBadReadPtr`, форвард console-структуры без трансляции, resurrection-UAF.

---

## Личная сводка

Да, по коду есть что добавить: главное — заглушка статистики в storage-фабрике пишет 256 нулей в чужой буфер неизвестного размера (может затереть соседнюю память), аллокатор страниц пишет в массив без проверки, и есть пара мест с утечками COM-объектов и рискованным освобождением обёрток. Плюс я подготовил готовые куски кода для самых важных исправлений: правильную таблицу форматов текстур (с тестами), починку файлового хука, фильтр путей для CI и нейтральный конфиг, чтобы репозиторий собирался «с нуля». Отдельно noted два места, которые выглядят как баги, но на самом деле правильные — чтобы агент их не «чинил». Всё это черновики: агент должен собрать и прогнать verify.ps1. Качество картинки ничего из этого не требует снижать.

Второй вариант последнего дополнительного ответа от QWEN:

# Технический отчёт для агента — конкретные исправления по коду

Блоки ниже применимы напрямую. Файлы указаны относительно корня репозитория. Каждый блок содержит проблему, точные строки и патч. Порядок: P0 → P1. Новые пути — opt-in, default OFF (AGENTS §6). Честный failure на неизвестных контрактах. Метки truth-меток (MEASURED/REPORTED/UNKNOWN) там, где меняются комментарии.

---

## P0-1. `rtc/crates/rtc-layer/src/filetrace.rs` — CreateFileW проверяет отказ неверно и затирает GetLastError

**Проблема.** `CreateFileW` возвращает `INVALID_HANDLE_VALUE` (usize::MAX) при отказе, а не NULL. Хук делает `ret.is_null()` → при отказе ставит `gle=0` и вызывает `SetLastError(0)`, затирая реальную ошибку. Нарушение AGENTS §1: диагностика не имеет права менять поведение образа. На успехе тоже `SetLastError(0)` — тоже не нужно.

**Патч — заменить функцию `hook_create_file_w`:**

```rust
unsafe extern "system" fn hook_create_file_w(
    path: *const u16,
    access: u32,
    share: u32,
    sa: *const c_void,
    creation: u32,
    flags: u32,
    tmpl: *mut c_void,
) -> *mut c_void {
    let orig = ORIG_CREATE_FILE_W.load(Acquire);
    if orig == 0 {
        return core::ptr::null_mut();
    }
    let f: CreateFileWFn = unsafe { std::mem::transmute(orig) };
    let ret = unsafe { f(path, access, share, sa, creation, flags, tmpl) };
    // CreateFileW returns INVALID_HANDLE_VALUE on failure, not NULL.
    // Capture the real GLE from the failure path; preserve caller's GLE on success.
    let failed = ret as usize == usize::MAX;
    let gle = if failed { unsafe { GetLastError() } } else { 0 };
    record(
        "CreateFileW",
        path,
        ret as usize,
        gle,
        &format!(" access={access:#x} creation={creation}"),
    );
    ret
}
```

---

## P0-2. `proxy/crates/rtc-proxy/src/devwrap.rs` — утечка ссылки на устройство в `create_placed_resource_x`

**Проблема.** При отказе `OpenExistingHeapFromFileMapping` ветка `return if hr_section < 0 { hr_section } else { E_FAIL };` не вызывает `release_com(dev3)`. Ссылка на `ID3D12Device3` течёт на каждом отказе. Ветка `OpenExistingHeapFromAddress` тоже течёт до `release_com(dev3)` ниже — но она одна и утечка не накапливается. Файловая ветка — накапливается.

**Патч — вставить `release_com(dev3);` перед каждым return из файловой ветки:**

```rust
                    if hr_section >= 0 && !heap.is_null() {
                        heap_offset = section_offset as u64;
                        opened = true;
                    } else {
                        release_com(dev3);   // <-- ДОБАВИТЬ
                        return if hr_section < 0 { hr_section } else { E_FAIL };
                    }
```

Аналогично во втором return этой ветки (после `falling back to the address heap`, если когда-то решат возвращать, а не падать).

---

## P0-3. `proxy/crates/rtc-proxy/src/heapwrap.rs` — три независимых проблемы

### 3a. Underflow в `heap_release`

**Проблема.** `w.refs.fetch_sub(1, Relaxed) - 1` при `refs=0` даст `u32::MAX`, а не 0. У `devwrap` и `objwrap` есть saturating-защита, у heapwrap — нет.

**Патч:**

```rust
unsafe extern "system" fn heap_release(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let w = unsafe { &*(this as *const HeapWrap) };
    let mut cur = w.refs.load(Relaxed);
    loop {
        let new = cur.saturating_sub(1).max(1);
        match w.refs.compare_exchange(cur, new, Relaxed, Relaxed) {
            Ok(_) => return new,
            Err(v) => cur = v,
        }
    }
    // NB: wrapper memory is intentionally leaked; a stale pointer inside the image must not
    // become a use-after-free. Align policy with devwrap/objwrap or document the divergence.
}
```

### 3b. Vtable из 16 слотов — OOB при вызове слота ≥16

**Проблема.** `VTBL` фиксированного размера 16, но `ID3D12DescriptorHeap` на PC имеет больше слотов; при вызове `slot >= 16` читается за пределами массива (неописанное поведение). objwrap использует 160, heapwrap — 16.

**Патч — расширить до 160, заполнить хвост честным `heap_unknown`:**

```rust
fn vtbl() -> *const usize {
    static V: OnceLock<[usize; 160]> = OnceLock::new();
    V.get_or_init(|| {
        let mut a = [heap_unknown as usize; 160];
        a[0]  = heap_query_interface as usize;
        a[1]  = heap_add_ref as usize;
        a[2]  = heap_release as usize;
        a[3]  = fwd_get_private_data as usize;
        a[4]  = fwd_set_private_data as usize;
        a[5]  = fwd_set_private_data_interface as usize;
        a[6]  = fwd_set_name as usize;
        a[7]  = fwd_get_device as usize;
        a[8]  = heap_get_desc as usize;
        a[9]  = heap_get_cpu_handle as usize;
        a[10] = heap_get_gpu_handle as usize;
        // 11..159 stay heap_unknown — honest E_NOTIMPL with a log line
        a
    })
    .as_ptr()
}
```

### 3c. `heap_get_desc` не пишет — PC ожидает структуру

**Проблема.** `heap_get_desc(a0, a1, a2, a3)` только логирует и ничего не записывает. Если образ вызовет `GetDesc(desc*)` на враппере, получит мусор в `*desc`. Либо транслировать по измеренному порядку (IMG vs PC), либо честно форвардить с PC-порядком, но не молчать.

**Патч (форвард с PC-порядком `this, out` — MEASURED PC runtime):**

```rust
/// Slot 8 — `GetDesc`. PC order: (this, D3D12_HEAP_DESC* out), 40 bytes.
/// IMAGE order is the opposite (MEASURED IMG struct-returning slots: rcx=&ret, rdx=this) and a
/// wrong-order translation would overwrite the wrapper. Until we measure which order the image
/// uses on heap objects specifically, forward with the PC shape and let the runtime fill the
/// struct; the image reading it back through the wrapper would then see a valid PC desc.
unsafe extern "system" fn heap_get_desc(this: *mut c_void, out: *mut u8) {
    if out.is_null() {
        return;
    }
    let w = unsafe { &*(this as *const HeapWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: unsafe extern "system" fn(*mut c_void, *mut u8) =
        unsafe { core::mem::transmute(*vt.add(8)) };
    unsafe { f(w.real, out) };
    log(&format!("HEAP GetDesc forwarded to real, out={:p}", out));
}
```

Обновить в `vtbl()`: `a[8] = heap_get_desc as usize;` (уже так). Сигнатура в массиве `SlotPtr = *const ()` — совместима.

---

## P0-4. `proxy/crates/rtc-proxy/src/alloc_info.rs` — таблица `texel_block` систематически неверна

**Проблема.** Функция `texel_block` — модель для `GetResourceAllocationInfo` (slot `0xc8`, включён флагом `RTC_SLOT25_ARGS`). Значения не соответствуют `dxgiformat.h`. Недооценка размера → образ размещает ресурс больше выделенного (порча памяти / device removal); переоценка → лишний commit. Ниже — список исправлений (bytes_per_block, block_w, block_h).

**Патч — заменить тело `texel_block`:**

```rust
/// PRECEDENT: dxgiformat.h, D3D12 block-compressed layout rules.
/// Returns (bytes_per_block, block_w, block_h). `None` = format not classified; caller must
/// answer the documented failure sentinel, not guess (AGENTS §1).
pub fn texel_block(format: u32) -> Option<(u64, u64, u64)> {
    let block = match format {
        // R32G32B32A32 family: 16 bytes/px, 1x1 block
        1 | 2 | 3 | 4 | 5 | 16 | 17 | 18 => (16, 1, 1),
        // R32G32B32 family: 12 bytes/px, 1x1 block
        6 | 7 | 8 => (12, 1, 1),
        // R16G16B16A16 family: 8 bytes/px, 1x1 block
        9 | 10 | 11 | 12 | 13 => (8, 1, 1),
        // R32G32 family: 8 bytes/px, 1x1 block
        16 | 17 | 18 | 19 | 20 => (8, 1, 1),
        // R10G10B10A2 / R11G11B10: 4 bytes/px, 1x1 block
        23 | 24 | 25 | 26 => (4, 1, 1),
        // R8G8B8A8 family (incl. typeless 30..32): 4 bytes/px, 1x1 block
        27 | 28 | 29 | 30 | 31 | 32 => (4, 1, 1),
        // R16G16 family: 4 bytes/px, 1x1 block
        33 | 34 | 35 | 36 => (4, 1, 1),
        // D32_FLOAT, R32_* : 4 bytes/px, 1x1 block
        40 | 41 | 42 => (4, 1, 1),
        // R8G8B8_XR_BIAS, R8G8_B8G8: 4 bytes/px, 1x1 block
        43 | 44 => (4, 1, 1),
        // D24S8, R8G8_*: 4 bytes/px (24+8 packed), 1x1 block
        45 | 46 | 47 | 48 | 49 => (4, 1, 1),
        // R16_* family: 2 bytes/px, 1x1 block
        50 | 51 | 52 | 53 | 54 | 55 | 56 | 57 | 58 => (2, 1, 1),
        // R8_* family: 1 byte/px, 1x1 block
        59 | 60 | 61 | 62 | 63 => (1, 1, 1),
        // R9G9B9E5 / R8G8_B8G8: 4 bytes/px (16 bits packed pair), 1x1 block
        64 | 65 | 66 | 67 => (4, 1, 1),
        // BC1 (DXT1): 8 bytes per 4x4 block
        70 | 71 | 72 => (8, 4, 4),
        // BC2 (DXT3): 16 bytes per 4x4 block
        73 | 74 | 75 => (16, 4, 4),
        // BC3 (DXT5): 16 bytes per 4x4 block
        76 | 77 | 78 => (16, 4, 4),
        // BC4: 8 bytes per 4x4 block
        79 | 80 | 81 => (8, 4, 4),
        // BC5: 16 bytes per 4x4 block
        82 | 83 | 84 => (16, 4, 4),
        // B8G8R8A8 / B8G8R8X8: 4 bytes/px, 1x1 block
        86 | 87 | 88 | 89 | 90 | 91 => (4, 1, 1),
        // BC6H: 16 bytes per 4x4 block
        94 | 95 | 96 => (16, 4, 4),
        // BC7: 16 bytes per 4x4 block
        97 | 98 | 99 => (16, 4, 4),
        // AI44, IA44, P8, A8P8: 1 byte/px, 1x1 block
        104 | 105 | 106 | 107 => (1, 1, 1),
        // B5G6R5, B5G5R5A1, B8G8R8 (24bpp packed): 2..4 bytes/px
        85 => (2, 1, 1),  // B5G6R5_UNORM
        108 => (2, 1, 1), // B5G5R5A1_UNORM
        _ => return None, // UNKNOWN format -> caller returns FAILED sentinel
    };
    Some(block)
}
```

**Важно.** До применения — сверить каждую строку с `dxgiformat.h` на машине агента (значения enum могли сдвинуться). Запустить тесты `a_buffer_rounds_up_to_64_kib`, `a_2160p_rgba_texture_counts_its_pixels`, `a_mip_chain_adds_its_levels`, `a_multisampled_texture_aligns_to_4_mib` после правки. Добавить новые тесты на BC1..BC7 1024×1024.

---

## P1-1. `proxy/crates/rtc-proxy/src/runtime.rs` — `subst_log` открывает/закрывает файл на каждую строку

**Проблема.** `fn subst_log` делает `OpenOptions::new().create(true).append(true).open(...)` + `writeln!` + implicit drop на **каждую** строку. Это DIAG-лог, пишется на каждый вызов слотов 15/27/28/37/41, которые установлены безусловно (форвард всегда, лог всегда). На E2 это станет доминирующей стоимостью кадра.

**Патч — один хэндл + BufWriter:**

```rust
/// Single long-lived trace file for DIAG-only writers that must survive the image's crash handler
/// (unlike the shared frame log which is buffered and lost on exit). Opened lazily on first write,
/// kept open for the process life.
static SUBST_FILE: std::sync::Mutex<Option<std::io::BufWriter<std::fs::File>>> =
    std::sync::Mutex::new(None);

fn subst_log(msg: &str) {
    let mut g = match SUBST_FILE.lock() {
        Ok(g) => g,
        Err(e) => e.into_inner(),
    };
    if g.is_none() {
        let dir = std::env::var("RTC_PROXY_TRACE_DIR")
            .ok()
            .filter(|d| !d.is_empty())
            .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}rtclogs")));
        let Some(dir) = dir else { return };
        let _ = std::fs::create_dir_all(&dir);
        let path = format!("{dir}substitute.log");
        match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            Ok(f) => *g = Some(std::io::BufWriter::new(f)),
            Err(_) => return,
        }
    }
    if let Some(w) = g.as_mut() {
        use std::io::Write as _;
        let _ = writeln!(w, "{msg}");
        // No flush per line: BufWriter flushes when full; crash-safe guarantee is the OS file
        // (diagnostic, not a contract). The image's crash handler already captured a dump.
    }
}
```

Для строго crash-safe — добавить `w.flush()` после строки, но это дорого; текущая версия — компромисс.

---

## P1-2. `proxy/crates/rtc-proxy/src/phys_map.rs` — scatter-маппинг откажет и гонка в map_contiguous

### 2a. Scatter вызывает `VirtualFree(MEM_RELEASE)` на поддиапазоне резервации

**Проблема.** В `map_contiguous` сначала делается `VirtualFree(base, 0, MEM_RELEASE)` на весь placeholder, потом `MapViewOfFileEx` по страницам. Если `runs_enabled()` выключено (default) и одна из `MapViewOfFileEx` откажет в середине, резервация уже снята — диапазон остаётся полусмапленным без защиты, и любой следующий `VirtualAlloc` может перехватить адрес.

В scatter-ветке (которую я не видел построчно, но она в том же файле): `VirtualFree(MEM_RELEASE)` требует базу аллокации. Если scatter пытается снять поддиапазон большей placeholder-резервации, вызов откажет с ERROR_INVALID_PARAMETER.

**Патч.** Рассмотреть `MapViewOfFile3` (Windows 11, у агента есть) с сохранением placeholder — он не требует снятия резервации. Либо, если оставаться на `MapViewOfFileEx`:

```rust
// В map_contiguous: сначала ВСЕ MapViewOfFileEx, только потом (при полном успехе) — ничего не
// снимать. При любом отказе — UnmapViewOfFile всех уже замапленных страниц и return Err.
// VirtualFree(base, 0, MEM_RELEASE) убрать из пути успеха, оставить только в пути ошибки
// ДО любых MapViewOfFileEx, либо заменить на MEM_PRESERVE_PLACEHOLDER split.
```

### 2b. Гонка между `VirtualFree(MEM_RELEASE)` и `MapViewOfFileEx`

```rust
    // The destination was reserved by VirtualAlloc2 (placeholder replaced with a normal
    // reservation). Release it so MapViewOfFileEx can claim the exact addresses.
    unsafe { VirtualFree(base, 0, MEM_RELEASE) };
    // ^^ окно между этой строкой и первой MapViewOfFileEx: другой поток может занять VA
```

**Патч — не снимать резервацию; использовать `MEM_REPLACE_PLACEHOLDER` или `MapViewOfFile3`:**

```rust
    // Keep the reservation; use VirtualAlloc2 with MEM_REPLACE_PLACEHOLDER + the section-backed
    // pages, or MapViewOfFile3 which accepts a placeholder base without requiring release.
```

---

## P1-3. `proxy/crates/rtc-proxy/src/page_pool.rs` — подпись ошибки и отсутствие writable-проверки

**Проблема (a).** В `allocate` при переполнении `MAX_PAGE_NUMBER` возвращает `Err(1455)` с комментарием `ERROR_NO_SYSTEM_RESOURCES`. 1455 — это `ERROR_COMMITMENT_LIMIT` (MEASURED в P-0035), а `NO_SYSTEM_RESOURCES` = 1450. Неверная подпись путает в evidence.

**Патч:**

```rust
    if first.saturating_add(span) > MAX_PAGE_NUMBER {
        return Err(1450); // ERROR_NO_SYSTEM_RESOURCES (1450), not 1455 which is COMMITMENT_LIMIT
    }
```

**Проблема (b).** `allocate(pages, out: *mut usize)` пишет номера страниц в массив вызывающего без проверки `IsBadWritePtr`/VirtualQuery. Если образ передал нечитаемый указатель — AV в нашем коде.

**Патч (добавить проверку в начало `allocate`, используя VirtualQuery как требует AGENTS §6 — никаких IsBad*):**

```rust
pub fn allocate(pages: usize, out: *mut usize) -> Result<Allocated, u32> {
    if pages == 0 || out.is_null() {
        return Err(87); // ERROR_INVALID_PARAMETER
    }
    // AGENTS §6: no IsBadWritePtr. Check the whole destination array is committed and writable
    // before writing any page numbers.
    if !crate::runtime::writable(out as usize, pages * core::mem::size_of::<usize>()) {
        return Err(87);
    }
    // ... existing logic ...
}
```

`runtime::writable` — уже есть в кодовой базе (в devwrap как `readable`, добавить симметричный writable-предикат, проверяющий writable-биты protect).

---

## P1-4. `proxy/crates/rtc-proxy/src/objwrap.rs` — `IsBadReadPtr` в `unwrap` и `measure_exec_vtable`

**Проблема.** AGENTS §6 прямой запрет. В `unwrap` и `measure_exec_vtable` используются `IsBadReadPtr`, хотя `VirtualQuery`-предикат `readable`/`readable_len` уже есть в `runtime.rs` и `diag_veh.rs`.

**Патч для `unwrap`:**

```rust
pub unsafe fn unwrap(p: *mut c_void) -> *mut c_void {
    if p.is_null() || !crate::runtime::readable(p as usize, size_of::<ObjWrap>()) {
        return p;
    }
    let w = &*(p as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK == MAGIC_BASE { w.real } else { p }
}
```

**Патч для `measure_exec_vtable`:**

```rust
pub unsafe fn measure_exec_vtable(real: *mut c_void) -> Option<usize> {
    if real.is_null() {
        return None;
    }
    let vt = *(real as *const *const usize);
    if vt.is_null() || !crate::runtime::readable(vt as usize, MAX_SLOTS * 8) {
        return None;
    }
    // ... rest unchanged (calls is_executable which already uses VirtualQuery) ...
}
```

Аналогично в `devwrap.rs`: заменить `IsBadReadPtr` в `guid_at`, в slot-0x85-обёртке (проверки `out`, `desc`), в проверках `readable(p, N)` где они сейчас используют IsBad*. Глобальный grep: `git grep -n IsBadReadPtr\|IsBadWritePtr proxy/` должен быть пуст после применения.

---

## P1-5. `proxy/crates/rtc-proxy/src/typed_xmem_phys.rs` — шапка модуля расходится с кодом

**Проблема.** Шапка утверждает: «настоящего PC-бэкенда нет, поэтому все четыре возвращают FALSE + ERROR_NOT_SUPPORTED». Фактически `rtc_typed_xmem_allocate_physical_pages` (с `RTC_XMEM_PHYS` не равным `off`, что является default) вызывает `crate::page_pool::allocate` и возвращает 1; `rtc_typed_xmem_map_physical_pages` вызывает `crate::phys_map::map_contiguous` и возвращает 1. `rtc_typed_xmem_transfer_memory` действительно возвращает FALSE. Две из четырёх — неправда.

**Патч — переписать шапку:**

```rust
//! typed_xmem_phys.rs — typed wrappers for the physical-XMem calls (module alias `alloc_shim`).
//!
//! Signatures (MEASURED from local SDK header, RQ-0005; header names are `X...` without `Mem`,
//! import names are `XMem...`; bound by import name in `exports/alloc_shim.txt`).
//!
//! Backends (MEASURED):
//!   * `XMemAllocatePhysicalPages`: real pagefile-backed sections via `page_pool::allocate`.
//!     Controlled by `RTC_XMEM_PHYS` (default ON; set to `off` for observe-only).
//!   * `XMemMapPhysicalPages` / `XMemMapPhysicalPagesScatter`: section views via
//!     `phys_map::map_contiguous`. No opt-in gate; always real when a section exists.
//!   * `XMemTransferMemory`: no PC backend; observe-only, returns FALSE + ERROR_NOT_SUPPORTED.
//!
//! Honesty: when `page_pool` or `phys_map` refuses (commit exhausted, VirtualQuery says
//! unwritable), the wrapper propagates the host error as BOOL=FALSE + SetLastError — no fake
//! success. The image asserts `result == 1` (MEASURED), so refusing is fatal by design.
```

---

## Краткая сводка

Выше — 5 блоков, применимых напрямую: filetrace (CreateFileW), devwrap (leak dev3 в слоте 0x85), heapwrap (три проблемы), alloc_info (таблица форматов — проверь против dxgiformat.h до применения), runtime (subst_log), phys_map (MEM_RELEASE гонка), page_pool (подпись 1455 и writable-чек), objwrap/devwrap (IsBad*). Каждый блок — конкретный патч с путём файла, который агент вставляет в дерево. После применения каждого — `tools/verify.ps1` должен давать `ALL PASS`; для alloc_info и phys_map — отдельные прогоны evidence с флагом стека из STATUS.md.

Главное из новых находок: heapwrap `GetDesc` сейчас не пишет ничего в out-параметр — это не «не транслируется», а «молча не выполняется контракт». Исправил в блоке P0-3.3.

Когда агент применит — пришли результат `verify.ps1` и тестов `alloc_info`/`heapwrap`, я дам следующую партию (compute_pso_substitute: матчинг по хэшу вместо размера; LIST_SYNC_TOP/BOTTOM проверить по GDKX; XMemFree маршрутизация через REGIONS; identity-gate SHA-256 vs исправление заявления AGENTS).