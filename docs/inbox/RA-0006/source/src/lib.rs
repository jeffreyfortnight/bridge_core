//! lib.rs — минимальная «склейка» typed-fix (RA-0004 + RQ-0005 + RQ-0006).
//!
//! ВАЖНО: оригинальный lib.rs proxy-крейтов в репозитории отсутствует. Если у вас он уже есть, НЕ заменяйте его целиком —
//! добавьте ОДНУ новую строку `pub mod typed_observe;` (RQ-0006). Остальные модули уже есть с RA-0004/RQ-0005.
//!
//! DllMain здесь намеренно нет: инициализация ленивая (typed_common::ensure_init), вне loader lock.

#![allow(clippy::missing_safety_doc)]

pub mod diag_veh;
pub mod typed_alloc;
pub mod typed_common;
pub mod typed_gfx;
pub mod typed_gfx_device; // RQ-0005
pub mod typed_observe; // RQ-0006
pub mod typed_xmem_phys; // RQ-0005
