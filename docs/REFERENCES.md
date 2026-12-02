# REFERENCES — что мы используем как эталон

Правило: **идеи и проверенные подходы можно брать, файлы дословно — нет.** Всё, что попадает в код, переписывается под нашу архитектуру и проверяется локально. Источник фиксируется здесь.

## Источники

| Источник | Статус | Что использовано |
|---|---|---|
| Local reference project `JEFFREYVI` (read-only) | REPORTED, проверено чтением docs | Идея observe-first; entry-spin до CRT; IAT как единая точка перехвата; экспорт-хук аллокатора как отпечаток образа; классы памяти StaticGpu/AccelStruct/Stream/HotBig/Readback; иерархия гейтов и честные метки |
| External browser agent, RA-0001 | UNTRUSTED → частично принято | Две artifact-архитектуры, suspended injection, observe-трамплины, E0–E9 |
| External browser agent, RA-0002 | UNTRUSTED → принято после E0 | Отложенная инициализация вне loader lock, `naked_asm!` таблица, split manifests |
| External browser agent, RA-0003 | UNTRUSTED → принято после проверки | Mode B proxy pack, дочерний PATH, pull-bridge через `rtc_proxy_info`, preflight/check |
| External browser agent, RA-0004 | UNTRUSTED → принято с локальными правками | Typed VM config, 5-й аргумент XMemVirtualAlloc, VEH-диагностика |
| Local SDK headers from GDKX archive | MEASURED, read-only | Сигнатуры `alloc_shim`, `gfx_x`, `apu_x`; размер/offsets `VmConfig` (32 bytes, align 8) |

## Почему это не «чужой клон»

- Наш слой — отдельные Rust crates: launcher, layer, proxy workspace. Нет копирования исходных файлов референса.
- Мы не используем чужие бинарники, ключи, проприетарные DLL и не запускаем foreign prebuilt.
- Каждое заимствованное решение переписано под наш конвейер и подтверждено локальным тестом или прямо помечено HYPOTHESIS/PRECEDENT.
- Где решение из референса оказалось неверным для нашего хоста (например, `gfx_vm fail` или large pages), оно заменено и причина записана в JOURNAL.

## Договорённость с пользователем

Брать эталонные решения и переписывать их под себя — разрешено и желательно. Важно не выдавать чужой результат за наш и не копировать код/данные без проверки.
