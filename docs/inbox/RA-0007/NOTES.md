# RA-0007 — review and disposition

Source: `analyze-rq-0007-documentation-request.zip` → `ANSWER.md` (UNTRUSTED external answer).
Reviewed and integrated 2026-12-02.

## Verdict

Correct, and it corrected us. Its central claim — that the image passes
`rcx = &return_slot, rdx = this` while the PC runtime expects the opposite — explained every
symptom we had, including the identical fault with no wrapper at all. Our own note "rdi holds
the device, so `this` arrived correctly" was wrong: `rdi` held whatever came in `rdx`, which
under the PC ABI is the return buffer.

## Integrated

- `devwrap.rs` (complete replacement) — 160-slot table, per-slot stubs, `rcx`/`rdx` swap for
  the two struct-returning slots (25, 26), `E_NOTIMPL` past slot 43, own
  `QueryInterface`/`AddRef`/`Release`, self-test on creation.
- Two Xbox slots we can serve ourselves: `0x180 CreateCommandQueueX` and
  `0x248 CreateCommandListX`, both translated to their PC counterparts with the PC IID
  substituted.
- Logging routed into our trace via `set_logger`, so everything lands in one file.

## Verified locally (MEASURED)

- `SELFTEST GetCustomHeapProperties(1,1..3)` — wrapper output byte-identical to a direct PC
  call, all three heap types.
- Device, 4 queues, 4 fences, allocator, list: all `hr=0x0`.
- Every IID the image asked for is a PC IID; no Xbox-specific interface id seen yet.

## Accepted with caution

- The self-test runs inside the create call. It is cheap and it proved the ABI swap, so it
  stays.
- `IsBadReadPtr` is deprecated but adequate for guarded reads of foreign pointers.

## Not accepted

- Nothing was copied into the build tree beyond the file the answer supplied for that purpose.
- The answer's slot-order guesses past `0x248` were not adopted; the log will tell us.

## Next

The answer's section 5.2 warned that handed-out objects will be called with the image's
struct-return order. That is exactly the next stop: the raw PC command list is called at
`0x418`/`0x420`, which do not exist on it.
