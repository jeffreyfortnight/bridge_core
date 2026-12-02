//! lib.rs — минимальная «склейка» typed-fix.
//!
//! ВАЖНО: оригинальный lib.rs proxy-крейтов в репозитории отсутствует. Если у вас он уже есть,
//! НЕ заменяйте его целиком — добавьте только четыре строки `pub mod` ниже и удалите/переименуйте
//! старые экспортируемые stub'ы `XMemVirtualAlloc` и `D3D12ConfigureVirtualMemoryX`
//! (иначе будет конфликт экспортов: нужен ровно один источник на имя).
//! Этот файл самодостаточен и собирается как есть (для проверки/офлайн-тестов).
//!
//! DllMain здесь намеренно нет: инициализация ленивая (typed_common::ensure_init), вне loader lock.

#![allow(clippy::missing_safety_doc)]

pub mod diag_veh;
pub mod typed_alloc;
pub mod typed_common;
pub mod typed_gfx;
