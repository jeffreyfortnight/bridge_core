# NOTES — RA-0013

Статус: **UNTRUSTED**. Внешний ответ, полученный от пользователя в архиве
`implement-rq-0013-in-rust.zip`. Ни одно утверждение не повышено до MEASURED без локальной проверки.

## Что поступило (MEASURED)

- Архив: 141195 байт, 18 записей, распакован 2026-12-03 05:43 в `docs/inbox/RA-0013/source/`.
- `source.zip` — копия исходного архива; `ANSWER.md` — копия `deliverable/RA-0013.md`.
- `source/devwrap.rs` — полная замена `proxy/crates/rtc-proxy/src/devwrap.rs`, 42682 байт.
- Остальные файлы архива (`index.html`, `package.json`, `package-lock.json`, `src/App.tsx`,
  `src/index.css`, `src/main.tsx`, `src/utils/cn.ts`, `tsconfig.json`, `vite.config.ts`) — посторонний
  Vite/React-каркас, в интеграцию не идёт.

## Ключевые утверждения автора

- MEASURED [BRIEF]: слот `0x85` = индекс 133 = offset `0x428`; `r9d=0xFFFFFFFF`; вызов
  `call [r10+0x428]`; после него `test edi,edi; setns r15b; js`.
- REPORTED [WEB, две публичные сторонние заметки, не GDKX]: слот 133 — создатель placed resource
  `(va, desc, state, clear, riid, out)`.
- HYPOTHESIS: `(this, void* va, const RESOURCE_DESC* desc, UINT state, const CLEAR_VALUE* clear,
  REFIID riid, void** out)`. Arity совпадает с байтами; автор не видел численные значения аргументов —
  в brief они были плейсхолдерами.
- PRECEDENT [публичный d3d12.h]: `IID_ID3D12Device3`, `IID_ID3D12Heap`, vtable-индексы 29
  (`CreatePlacedResource`) и 48 (`OpenExistingHeapFromAddress`), `sizeof(D3D12_RESOURCE_DESC)=56`.
- REPORTED [MS]: `OpenExistingHeapFromAddress` оборачивает весь VirtualAlloc-регион, поэтому
  offset = `va - allocation_base`.
- Автор прямо говорит: GDKX недоступен, авторитетной сигнатуры нет, код не запускался, проверка
  только `cargo check` на rustc 1.100.1.

## Локальная проверка (MEASURED)

- Дифф против рабочего `devwrap.rs` (после нормализации CRLF→LF): 271 добавленная строка,
  4 удалённые строки — только комментарий `experiment_s_ok_85` и форматирование выражения
  `experiment`. Логика P-0007…P-0018 сохранена, включая `ring={:?}` и `experiment_s_ok_85`.
- Новый код по умолчанию выключен: `RTC_DEV_SLOT85_IMPL=1` / `BRIDGE_SLOT85_IMPL=1`.
  При выключенном флаге `install_overrides()` не трогает слот `0x85`, остаётся честный
  логирующий `E_NOTIMPL`.
- Проверка по локальному `Windows Kits 10.0.22621.0\um\d3d12.h`: IID Device3/Heap/Resource,
  порядок `OpenExistingHeapFromAddress` после `CreatePipelineState`, поля `D3D12_RESOURCE_DESC` —
  совпадают с кодом (PRECEDENT, подтверждено локально).
- Тесты: 52/52 `gfx_x` (49 старых + 3 новых) и 29/29 `alloc_shim`; `rtc-proxy-build build` +
  `check --exe <image>` — OK, 0 пропущенных импортов во всех 7 модулях.
- Диагностический прогон pid 21252 (`RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1`):
  `riid={696442be-a72e-4059-bc79-5b5c98040fad}` = `ID3D12Resource` (locally identified),
  `type=0x40000` (`MEM_MAPPED`), `OpenExistingHeapFromAddress hr=0x0`, но
  `CreatePlacedResource hr=0x80070057 (E_INVALIDARG)`. Стоп остался `IMG+0x19f4f58`, `rax=0`.
  Логи: `slot85-run.typed.log`, `rtc-21252.log`.
  => Аргументы `rdx=va`, `r8=desc`, `stk1=riid`, `stk2=out` подтверждены для этого прогона;
  предсказание автора об отказе `OpenExistingHeapFromAddress` на MEM_MAPPED — опровергнуто.
  Причина `E_INVALIDARG` — UNKNOWN.

## Решение по интеграции

Интегрировать как **диагностический opt-in** P-0019: честный fail-closed перевод в PC D3D12,
без подмены `S_OK`. Сигнатура остаётся HYPOTHESIS — в документах пометить явно. DIAG-ONLY
`RTC_DEV_EXPERIMENT_S_OK_85` сохранить выключенным по умолчанию.

## Что не принято без проверки

- Утверждение «slot 133 = CreatePlacedResourceX» — не MEASURED, только HYPOTHESIS/REPORTED.
- Любая трактовка `stk1` как riid и `stk2` как out без реального прогона с логом.
- Посторонние frontend-файлы из архива в проект не идут.
