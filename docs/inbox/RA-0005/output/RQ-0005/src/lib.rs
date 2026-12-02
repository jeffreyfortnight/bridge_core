//! lib.rs — минимальная «склейка» typed-fix (RA-0004 + RQ-0005).
//!
//! ВАЖНО: оригинальный lib.rs proxy-крейтов в репозитории отсутствует. Если у вас он уже есть,
//! НЕ заменяйте его целиком — добавьте только две новые строки `pub mod` (typed_gfx_device, typed_xmem_phys),
//! остальные четыре уже есть с RA-0004. Старые экспортируемые stub'ы `D3D12XboxCreateDevice`,
//! `XMemMapPhysicalPages`, `XMemMapPhysicalPagesScatter`, `XMemAllocatePhysicalPages`, `XMemTransferMemory`
//! нужно удалить/переименовать: одно имя экспорта — один источник.
//!
//! DllMain здесь намеренно нет: инициализация ленивая (typed_common::ensure_init), вне loader lock.

#![allow(clippy::missing_safety_doc)]

pub mod diag_veh;
pub mod typed_alloc;
pub mod typed_common;
pub mod typed_gfx;
pub mod typed_gfx_device; // RQ-0005
pub mod typed_xmem_phys; // RQ-0005
