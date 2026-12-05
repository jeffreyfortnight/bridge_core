# P-0046 — GCL console→PC slot map (derived from headers)

Sources of record (MEASURED, read locally 2026-12-05):
- Console: d3d12_xs.h (GDKX 10.0.26100.9661), interface ID3D12GraphicsCommandList6 + bases ID3D12GraphicsCommandList..5, ID3D12CommandList, ID3D12DeviceChild, ID3D12Object, IGraphicsUnknown. Three copies in the GDKX (Scarlett gameKit, Scarlett toolKit, gen9) are byte-identical (SHA-256 48571F6A…F725A).
- PC: Windows SDK d3d12.h 10.0.22621.0, ID3D12GraphicsCommandList + ID3D12GraphicsCommandList1..7.

## Key result: the console base is NOT a uniform shift of PC

- Console ID3D12GraphicsCommandList6 = **146 slots (0..145)**. PC ID3D12GraphicsCommandList7 = **81 slots (0..80)**.
- Slots 0..27 are 1:1 (QueryInterface..ExecuteBundle).
- **Reorder at 28..31**: console BeginQuery/EndQuery/ResolveQueryData/SetPredication sit at 28..31 (right after ExecuteBundle), while PC puts SetDescriptorHeaps at 28 and those four queries at 52..55.
- Console 32..58 = PC 28..54 (shift -4). Console 59,60 (InsertGpuMarker,InsertTimingMarker) are console-only. Console 61 ExecuteIndirect = PC 59.
- Console 62..106 are console-only …X methods. Console 107..123 = PC 60..76 (shift -47). 124,125 console-only. 126,127 = PC 77,78. 128 console-only. 129 DispatchMesh = PC 79. 130..145 console-only (incl ResetX=139).
- Therefore a single shift (0, -1, or any) is WRONG. A per-slot name map is required (built below).

## Answers to the brief's questions
- **shift 0 / 1:1?** NO. There is a reordering + console-only insertions mid-table. Uniform shift refuted by d3d12_xs.h.
- **LIST_PC_ALIGNED?** Not a single bound. Leading 1:1 run = 28 slots (0..27). The full mapping is the per-slot table below.
- **0x47 (71) / 0x48 (72)?** = Write32BitValueBottomOfPipeX / Write64BitValueBottomOfPipeX — **console-only** (no PC equivalent). The review's RSSetShadingRateImage/DispatchMesh guess is WRONG.
- **ResetX=139, sync 131/132?** Confirmed console-only (SyncTopOfPipeX=131, SyncBottomOfPipeX=132, ResetX=139).

## Per-slot map (console slot → method → PC slot, or console-only)

| Console | Method | PC |
|---:|---|---:|
| 0 | QueryInterface | 0 |
| 1 | AddRef | 1 |
| 2 | Release | 2 |
| 3 | GetPrivateData | 3 |
| 4 | SetPrivateData | 4 |
| 5 | SetPrivateDataInterface | 5 |
| 6 | SetName | 6 |
| 7 | GetDevice | 7 |
| 8 | GetType | 8 |
| 9 | Close | 9 |
| 10 | Reset | 10 |
| 11 | ClearState | 11 |
| 12 | DrawInstanced | 12 |
| 13 | DrawIndexedInstanced | 13 |
| 14 | Dispatch | 14 |
| 15 | CopyBufferRegion | 15 |
| 16 | CopyTextureRegion | 16 |
| 17 | CopyResource | 17 |
| 18 | CopyTiles | 18 |
| 19 | ResolveSubresource | 19 |
| 20 | IASetPrimitiveTopology | 20 |
| 21 | RSSetViewports | 21 |
| 22 | RSSetScissorRects | 22 |
| 23 | OMSetBlendFactor | 23 |
| 24 | OMSetStencilRef | 24 |
| 25 | SetPipelineState | 25 |
| 26 | ResourceBarrier | 26 |
| 27 | ExecuteBundle | 27 |
| 28 | BeginQuery | 52 |
| 29 | EndQuery | 53 |
| 30 | ResolveQueryData | 54 |
| 31 | SetPredication | 55 |
| 32 | SetDescriptorHeaps | 28 |
| 33 | SetComputeRootSignature | 29 |
| 34 | SetGraphicsRootSignature | 30 |
| 35 | SetComputeRootDescriptorTable | 31 |
| 36 | SetGraphicsRootDescriptorTable | 32 |
| 37 | SetComputeRoot32BitConstant | 33 |
| 38 | SetGraphicsRoot32BitConstant | 34 |
| 39 | SetComputeRoot32BitConstants | 35 |
| 40 | SetGraphicsRoot32BitConstants | 36 |
| 41 | SetComputeRootConstantBufferView | 37 |
| 42 | SetGraphicsRootConstantBufferView | 38 |
| 43 | SetComputeRootShaderResourceView | 39 |
| 44 | SetGraphicsRootShaderResourceView | 40 |
| 45 | SetComputeRootUnorderedAccessView | 41 |
| 46 | SetGraphicsRootUnorderedAccessView | 42 |
| 47 | IASetIndexBuffer | 43 |
| 48 | IASetVertexBuffers | 44 |
| 49 | SOSetTargets | 45 |
| 50 | OMSetRenderTargets | 46 |
| 51 | ClearDepthStencilView | 47 |
| 52 | ClearRenderTargetView | 48 |
| 53 | ClearUnorderedAccessViewUint | 49 |
| 54 | ClearUnorderedAccessViewFloat | 50 |
| 55 | DiscardResource | 51 |
| 56 | SetMarker | 56 |
| 57 | BeginEvent | 57 |
| 58 | EndEvent | 58 |
| 59 | InsertGpuMarker | console-only |
| 60 | InsertTimingMarker | console-only |
| 61 | ExecuteIndirect | 59 |
| 62 | CopyMemoryToMemoryX | console-only |
| 63 | FillMemoryWith32BitValueX | console-only |
| 64 | FillMemoryWith64BitValueX | console-only |
| 65 | FillMemoryWith128BitValueX | console-only |
| 66 | SetOcclusionQueryControlX | console-only |
| 67 | SetPerfectOcclusionQueriesX | console-only |
| 68 | SetHiStencilControlX | console-only |
| 69 | FlushPipelineX | console-only |
| 70 | OMSetDepthBoundsX | console-only |
| 71 | Write32BitValueBottomOfPipeX | console-only |
| 72 | Write64BitValueBottomOfPipeX | console-only |
| 73 | Wait32BitValueX | console-only |
| 74 | Wait64BitValueX | console-only |
| 75 | SetPixelShaderDepthForceZOrderX | console-only |
| 76 | ExecuteIndirectBundleX | console-only |
| 77 | SetupOrderedAppendCounterX | console-only |
| 78 | WriteGDSX | console-only |
| 79 | ReadGDSX | console-only |
| 80 | DispatchX | console-only |
| 81 | SetHiStencilStateX | console-only |
| 82 | RSSetMSAAParametersX | console-only |
| 83 | DrawIndexedX | console-only |
| 84 | NopX | console-only |
| 85 | CopyTextureRegionX | console-only |
| 86 | CopyResourceX | console-only |
| 87 | Deprecated_SetPredicationBufferX | console-only |
| 88 | Deprecated_AdvancePredicationX | console-only |
| 89 | ExecuteCommandListsX | console-only |
| 90 | Write32BitValueTopOfPipeX | console-only |
| 91 | Write64BitValueTopOfPipeX | console-only |
| 92 | Write32BitValueBottomOfShaderX | console-only |
| 93 | GetExecutionCommandSizeX | console-only |
| 94 | CloseBundleX | console-only |
| 95 | KickoffX | console-only |
| 96 | RSSetDepthBiasX | console-only |
| 97 | SetGraphicsShaderLimitsX | console-only |
| 98 | SetComputeShaderLimitsX | console-only |
| 99 | SetResourceCompressionStateX | console-only |
| 100 | DispatchMeshX | console-only |
| 101 | DriverHintX | console-only |
| 102 | StartCountersX | console-only |
| 103 | SampleCountersX | console-only |
| 104 | StopCountersX | console-only |
| 105 | SetDeferredPrimitiveBatchBinningX | console-only |
| 106 | DeferredPrimitiveBreakBatchX | console-only |
| 107 | AtomicCopyBufferUINT | 60 |
| 108 | AtomicCopyBufferUINT64 | 61 |
| 109 | OMSetDepthBounds | 62 |
| 110 | SetSamplePositions | 63 |
| 111 | ResolveSubresourceRegion | 64 |
| 112 | SetViewInstanceMask | 65 |
| 113 | WriteBufferImmediate | 66 |
| 114 | SetProtectedResourceSession | 67 |
| 115 | BeginRenderPass | 68 |
| 116 | EndRenderPass | 69 |
| 117 | InitializeMetaCommand | 70 |
| 118 | ExecuteMetaCommand | 71 |
| 119 | BuildRaytracingAccelerationStructure | 72 |
| 120 | EmitRaytracingAccelerationStructurePostbuildInfo | 73 |
| 121 | CopyRaytracingAccelerationStructure | 74 |
| 122 | SetPipelineState1 | 75 |
| 123 | DispatchRays | 76 |
| 124 | CpuValidateResultX | console-only |
| 125 | BuildRaytracingAccelerationStructureFromCanonicalBVH | console-only |
| 126 | RSSetShadingRate | 77 |
| 127 | RSSetShadingRateImage | 78 |
| 128 | RSSetShadingRateX | console-only |
| 129 | DispatchMesh | 79 |
| 130 | BuildRaytracingAccelerationStructureBatchedX | console-only |
| 131 | SyncTopOfPipeX | console-only |
| 132 | SyncBottomOfPipeX | console-only |
| 133 | BuildRaytracingAccelerationStructureBatched2X | console-only |
| 134 | DispatchRaysX | console-only |
| 135 | PrefetchMemoryX | console-only |
| 136 | PrefetchPipelineStateX | console-only |
| 137 | Write32BitValueBottomOfPipe2X | console-only |
| 138 | Write64BitValueBottomOfPipe2X | console-only |
| 139 | ResetX | console-only |
| 140 | ResourceBarrierX | console-only |
| 141 | SetShaderScratchSpaceX | console-only |
| 142 | OMSetSampleMaskX | console-only |
| 143 | WritePRTLODStatisticsX | console-only |
| 144 | EnableLiveDebuggingX | console-only |
| 145 | SetComputeShaderLaunchParametersX | console-only |

