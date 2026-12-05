# NOTES — RA-0014 (Qwen review)

Источник: `QWEN-OUTPUT.md`, внешний обзор публичного дерева на `f64e88b`, получен 2026-12-05.
Метка: **UNTRUSTED**. Ни одно утверждение не принято без проверки по коду, заголовку или прогону.

## Принято и исправлено (P-0037)

| Находка | Проверка | Что сделано |
|---|---|---|
| `alloc_info::texel_block` сдвинут относительно `DXGI_FORMAT` | MEASURED: enum сверен с `Windows Kits/10/Include/10.0.22621.0/shared/dxgiformat.h` | Таблица переписана по enum; R1 и планарные видеоформаты отвечают `None`; добавлены тесты на BC1/BC2/BC3/BC4/BC5/BC6H/BC7 и упакованные форматы |
| `CreateFileW` отказ = NULL | MEASURED по контракту Win32 | Отказ = `INVALID_HANDLE_VALUE`; GLE сохраняется и восстанавливается после записи лога |
| `heapwrap::heap_release` underflow | Чтение кода | `refs=0` больше не уходит в `u32::MAX`; реальный heap освобождается один раз (`freed`) |
| vtable `heapwrap` из 16 слотов | Чтение кода | 160 слотов, хвост — честный `E_NOTIMPL` |
| `page_pool::allocate` пишет в массив без проверки | Чтение кода | `VirtualQuery`-предикат `writable` до первой записи; ошибка ёмкости возвращает `ERROR_INVALID_PARAMETER`, а не 1455 |
| `typed_cred::get_stats` пишет 0x100 нулей | Чтение кода | Размер структуры UNKNOWN → буфер не трогается, строка в лог |
| `IsBadReadPtr`/`IsBadWritePtr` | `git grep` | Заменены на `VirtualQuery`-предикаты в `devwrap` и `objwrap`; в `proxy/` и `rtc/` их больше нет |
| CI: чистый checkout не собирает пак | MEASURED: `proxy/modules.toml` теперь tracking, `verify.ps1` ALL PASS | Реальные имена модулей в репозитории; example-файл не нужен |
| Утечка `dev3` в слоте 0x85 | Чтение кода | `release_com(dev3)` на ветке отказа |

## Отклонено (патч Qwen небезопасен или неверен)

- **`heap_get_desc` форвардить с PC-порядком `(this, out)`** — порядок для этого объекта не измерен.
  Комментарий модуля прямо предупреждает, что догадка перезапишет враппер; оставлено «лог без записи»,
  риск записан в `STATUS.md`.
- **CAS-цикл `heap_release` с `new = cur.saturating_sub(1).max(1)`** — никогда не доходит до нуля,
  реальный heap не освободится. Взят простой guard.
- **Таблица форматов из первого ответа Qwen** — сдвиг на 4 значения (BC1 начинается с 70, а не 66;
  96 — BC6H_SF16, а не AYUV). Вторая таблица тоже содержит ошибки. Источник истины — заголовок.
- **`get_stats`: писать `STATS_SIZE` нулей** — размер не измерен; `0x100` был догадкой, которая и была
  исходным багом.
- **Сделать `verify.ps1 -Exe` обязательным** — владелец отменил правило зеркала; путь к образу теперь
  легален в репозитории, и одна команда остаётся одной командой.

## Осталось (P1, не P0; в этот коммит не входит)

- Горячий путь логирования (`emit_trace`, `log_call`, `subst_log` open/close на строку) — до E2.
- Время жизни COM при resurrection, учёт heap'ов и commit.
- Гонка `phys_map::map_contiguous` и `MEM_RELEASE` на поддиапазоне.
- `create_command_signature_x`: `unwrap(root)` и обёртка выхода.
- `XMemFree` → `HeapFree` для любого указателя; реестр `REGIONS`.
- SHA-256 identity: заявление в AGENTS исправлено на «RVA + size; hash записан, не проверяется».

## Проверка

MEASURED 2026-12-05: `tools/verify.ps1` → `ALL PASS`; `gfx_x` 73/73, `alloc_shim` 57/57, `rtc` 6/6;
`check --exe` — 0 missing imports в 7 модулях.
