# RQ-0004 — typed-fix

Метки: **MEASURED** (из ваших данных/проверено мной), **PRECEDENT** (сторонний/публичный источник, на вашем образе не проверен), **HYPOTHESIS**, **UNKNOWN**.

## Файлы

| Файл | Назначение |
|---|---|
| `typed_alloc.rs` | typed `XMemVirtualAlloc`, 5 аргументов, явная трансляция в `VirtualAlloc` |
| `typed_gfx.rs` | typed `D3D12ConfigureVirtualMemoryX`, struct 32 байта, 3 режима output |
| `typed_common.rs` | trace-sink (точка интеграции), политики из env, HRESULT-константы |
| `diag_veh.rs` | наблюдающий VEH: где именно бросается `0x80000003` |
| `lib.rs` | только `pub mod` (не заменяйте им свой lib.rs целиком) |
| `build.rs` | `typed=` → `/EXPORT:Имя=символ` + проверка, что символ существует |
| `exports/gfx_x.txt`, `exports/alloc_shim.txt` | `typed=` mapping |

Куда класть: `*.rs` кроме `build.rs` → `src/` proxy-крейта, `build.rs` → корень крейта, `exports/` → корень крейта.
Сборка: `RTC_PROXY_ALIAS=gfx_x cargo build --release` (и `alloc_shim`).

## Что исправлено и почему

1. **5-й аргумент.** MEASURED: в trace его нет. HYPOTHESIS причины: argument-agnostic трамплин читает только rcx/rdx/r8/r9. PRECEDENT (ABI x64): 5-й лежит в `[rsp+0x28]`. Wrapper объявляет все 5 параметров, `PageProtection: u32` (старшие 32 бита слота не определены). Условие: до wrapper'а управление доходит через `jmp`, не через `call`.
2. **`AllocationType`.** MEASURED арифметика: `0x20402000 = MEM_RESERVE | MEM_64K_PAGES` (`MEM_64K_PAGES = MEM_LARGE_PAGES | MEM_PHYSICAL`, winnt.h). PRECEDENT (MS Learn): `MEM_PHYSICAL` допустим только с одним `MEM_RESERVE`, `MEM_64K_PAGES` документирован для `VirtualAlloc2`. HYPOTHESIS: прямой `VirtualAlloc(0x20402000)` на PC даёт `ERROR_INVALID_PARAMETER`. Поэтому бит-подсказка 64K **отбрасывается явно** (в trace пишется `dropped_type`), остальное идёт как есть. `RTC_XMEM_64K=reject` вместо этого честно вернёт NULL.
3. **`PageProtection`.** PRECEDENT: младший байт = Win32 protection. Не-Win32 значение → NULL + `ERROR_INVALID_PARAMETER`; старшие биты не транслируются и **логируются** (`dropped_prot`). Ничего не подставляется.
4. **`XMemFlags`.** UNKNOWN как целое. PRECEDENT-декод битов: `0x01 CPU`, `0x02 GRAPHICS`, `0x10 TOOL`, `0x20 MAPPABLE`, `0x80 BANDWIDTH`, `>>40` tag. По нему ваши вызовы читаются как `0x21 = CPU|MAPPABLE`, `0x3 = CPU|GRAPHICS`. По умолчанию биты **только логируются**; неизвестные биты помечаются `undecoded`. `RTC_XMEM_FLAGS=precedent` включает консольные клиентские проверки.
5. **`D3D12ConfigureVirtualMemoryX`.** Читает вход (логирует 32 байта до/после), пишет **только** два output-поля, `_pad` и input не трогает. Layout проверен `const`-assert'ами (size 32, align 8, offsets 0/4/8/16/24). `NULL` → `E_POINTER`, не-8-выровненный → `E_INVALIDARG`.

## Output-значения для PC: UNKNOWN

На PC нет эквивалента «диапазона валидных графических адресов»: GPU VA непрозрачны. Поэтому режимы выбираются явно (`RTC_GFX_VM`):

| Режим | HRESULT | Min / Max | Метка |
|---|---|---|---|
| `fail` (по умолчанию) | `E_NOTIMPL`, output не тронут | — | UNKNOWN |
| `precedent` | `S_OK` | 2 GiB (`0x80000000`) / 159.375 GiB (`0x27D8000000`) | PRECEDENT, одиночный сторонний источник; это раскладка консоли, не PC; Max там «оценка по умолчанию» |
| `alloc_range` | `S_OK` | [min base, max end] выданных `XMemVirtualAlloc`-регионов | HYPOTHESIS |

PRECEDENT (тот же источник): вызывающий проверяет `SUCCEEDED(hr)` и **не читает** output обратно; после создания устройства вызов на консоли даёт `E_FAIL`. Если верно, для образа важен знак HRESULT.

## Что неизвестно о причине breakpoint (два конкурирующих объяснения)

* **H1:** образ делает assert на `XMemVirtualAlloc == NULL` (второй вызов вернул `0x0`). PRECEDENT: на невыполненный XMem-контракт образы падают в crash-reporter.
* **H2:** образ проверяет результат `D3D12ConfigureVirtualMemoryX`.

Ваш trace синхронный и заканчивается на Configure, поэтому он **не различает H1 и H2**: при H1 последний вызов тоже был бы Configure. Различает эксперимент ниже.

## Дешёвые эксперименты (по одному прогону, меняется только env)

Выставляется в дочернем окружении launcher'а; trace пишется вне папки образа (`RTC_TYPED_TRACE` или `%TEMP%\rtc-typed-<pid>.log`).

| Прогон | env | Что узнаём |
|---|---|---|
| **E1c-0** | (по умолчанию) | Реальные значения `a4` (5-й аргумент), `gle` двух allocs. Где бросается breakpoint: строка `VEH ... at=IMG+rva` и `bt[...]` относительно последнего typed-вызова. |
| **E1c-B** | `RTC_GFX_VM=precedent` | Исчезает ли breakpoint после того, как оба alloc успешны и Configure вернул `S_OK`. |
| **E1c-C** | `RTC_GFX_VM=alloc_range` | То же, но с диапазоном из реальных регионов. Если B и C ведут себя одинаково → output образ не читает (подтверждает PRECEDENT). |
| **E1c-D** | `RTC_XMEM_FLAGS=precedent` | Отклоняет ли консольная валидация что-то из ваших вызовов. |

Как читать:
* E1c-0 ломается раньше/иначе, чем сейчас (на 1-м alloc) → H1 (alloc важнее Configure).
* E1c-0 доходит до Configure и ломается после `E_NOTIMPL`, а B проходит дальше → H2 (нужен `S_OK`).
* B проходит дальше, а `rva` следующего breakpoint другой → это уже следующий контракт; шлите trace.

## Чего я не проверял (честно)

* Не компилировал и не линковал под MSVC, не запускал на Windows. Сделано: `cargo test` на хосте (17 тестов чистой логики трансляции/решений) и `cargo check --target x86_64-pc-windows-msvc` без предупреждений. rustc был 1.100.1, не 1.98.0.
* UNKNOWN: формат вашего `exports/*.txt` (предположил `Имя typed=символ`), ваш `build.rs`/`lib.rs`, ваш трейсер, имена двух остальных экспортов `gfx_x` и 11 остальных `alloc_shim`.
* UNKNOWN: согласованность с вашими `XMemMapPhysicalPages*`. Для `XMEM_MAPPABLE` я выдаю **обычный** reserve (не placeholder); последующий map должен коммитить внутри него. В trace пишется напоминание.
* Старые экспортируемые stub'ы `XMemVirtualAlloc` / `D3D12ConfigureVirtualMemoryX` нужно удалить или переименовать: одно имя экспорта — один источник.
* HYPOTHESIS: при дубле `/EXPORT` MSVC берёт первую спецификацию (LNK4197) — на это не полагайтесь.
