# IMG+0x2478440 — локальный статический разбор (MEASURED)

Документ создан по шагу 1 плана из RA-0011. Образ читался **read-only**, никакой код не запускался.
Все адреса — нейтральные `IMG+offset`. Метки: MEASURED — посчитано из байт/логов на этой машине,
REPORTED — из внешнего ответа, HYPOTHESIS — наша гипотеза.

## Что найдено в байтах

- PE32+, `ImageBase=0x140000000`, 10 секций; `IMG+0x2478440` лежит в `.text` (file offset `0x2477840`). MEASURED.
- Косвенные вызовы через IAT внутри callee:
  - `+0x95` → `RegisterClassExA`; затем `test ax,ax; je +0x2c3` → переход к failure-exit.
  - `+0xfa` → `CreateWindowExA`; `test rax,rax; je +0x25e` → `xor esi,esi; mov eax,esi; ret` (FAIL, AL=0).
  - `+0x113` → `ShowWindow`. MEASURED: слоты IAT сопоставлены с таблицей импорта (68 дескрипторов, 587 слотов).
- `+0x177`: `E8` в thunk `IMG+0x5f3fd80`, который есть `jmp [IMG+0x6793c18]` — это наш typed
  `D3D12XboxCreateDevice`. Дальше `mov ecx,eax; mov esi,eax; call IMG+0x4e9b660; test esi,esi; js`
  при отрицательном HRESULT уходит на тот же failure-exit (`AL=0`). MEASURED.
- `IMG+0x4e9b660` — helper: `mov esi,ecx; test ecx,ecx; js ...; mov eax,esi; ret`, то есть
  возвращает HRESULT; внутренние guard'ы вида `test al,al; jns +1; int3` проверяют `SUCCEEDED(hr)`. MEASURED.
- После device create функция вызывает device slot `0xd0` трижды (это `GetCustomHeapProperties`
  для heap types 1/2/3), затем slot `0x40` (`CreateCommandQueue`) и снова проверяет HRESULT.
- Единственный явный failure-exit в начале функции: `+0x361..+0x390` — release,
  `xor esi,esi`, `mov eax,esi`, `ret`. Успешные пути уходят дальше в тело функции (примерно 12.8 KB)
  и имеют exit'ы около `+0x21af`, `+0x2b16`, `+0x3221` (точный выбор exit'а пока не измерен). MEASURED статически.

## Что дал runtime-лог run 22484

- `D3D12XboxCreateDevice ... -> hr=0x0` (S_OK), `DEV CreateCommandQueue(base) hr=0x0`.
- Все `DEV CreateCommandQueueX`, `CreateFence`, `CreateCommandAllocator`, `CreateCommandListX`
  в логе имеют `hr=0x0`; `QueryInterface` для IDXGIDevice — `0x80004002`, но это отдельный путь.
- `DEV slot=0x85 off=0x428 (#1) ... -> E_NOTIMPL` был вызван, но после него продолжаются
  map/unmap-вызовы, то есть он не закрыл функцию напрямую.
- Все `XMemVirtualAlloc` и `XMemMapPhysicalPages` перед stop вернули успех; `rax=0` на guard'е.
- `last_typed_call` в VEH — `D3D12XboxCreateDevice`, но это только последний *typed* вызов,
  не последний COM-вызов внутри `IMG+0x2478440`.

## Вывод

1. Требование `AL != 0` подтверждено; принудительный `AL=1` запрещён (скрыл бы причину). MEASURED.
2. `IMG+0x2478440` — это возврат булева из большой window/graphics initialization routine:
   создаёт window class/window, Xbox device, queue/fence/allocator/list и отображает память. MEASURED статически.
3. Простой ответ «D3D12XboxCreateDevice вернул ошибку» **опровергнут логом**: он вернул `0x0`. MEASURED.
4. Точный exit, вернувший `AL=0`, остаётся **UNKNOWN**. HYPOTHESIS: один из поздних COM-вызовов
   или проверок состояния после memory mapping; нужен hardware breakpoint tracer или логирование
   конкретных поздних слотов.
5. Никакие исходники не менялись; архив RA-0011 не содержал Rust-файлов.
