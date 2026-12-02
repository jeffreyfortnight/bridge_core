import { useState } from "react";
import readme from "../output/typed-fix/README.md?raw";
import typedAlloc from "../output/typed-fix/typed_alloc.rs?raw";
import typedGfx from "../output/typed-fix/typed_gfx.rs?raw";
import typedCommon from "../output/typed-fix/typed_common.rs?raw";
import diagVeh from "../output/typed-fix/diag_veh.rs?raw";
import libRs from "../output/typed-fix/lib.rs?raw";
import buildRs from "../output/typed-fix/build.rs?raw";
import gfxTxt from "../output/typed-fix/exports/gfx_x.txt?raw";
import allocTxt from "../output/typed-fix/exports/alloc_shim.txt?raw";

const FILES = [
  { path: "README.md", body: readme },
  { path: "typed_alloc.rs", body: typedAlloc },
  { path: "typed_gfx.rs", body: typedGfx },
  { path: "typed_common.rs", body: typedCommon },
  { path: "diag_veh.rs", body: diagVeh },
  { path: "lib.rs", body: libRs },
  { path: "build.rs", body: buildRs },
  { path: "exports/gfx_x.txt", body: gfxTxt },
  { path: "exports/alloc_shim.txt", body: allocTxt },
];

export default function App() {
  const [active, setActive] = useState(0);
  const [copied, setCopied] = useState(false);
  const file = FILES[active];

  const copy = async () => {
    await navigator.clipboard.writeText(file.body);
    setCopied(true);
    setTimeout(() => setCopied(false), 1200);
  };

  return (
    <div className="min-h-screen bg-slate-950 text-slate-200">
      <header className="border-b border-slate-800 px-6 py-4">
        <h1 className="text-lg font-semibold text-white">RQ-0004 · typed-fix</h1>
        <p className="text-sm text-slate-400">
          output/typed-fix/ — typed wrapper'ы для XMemVirtualAlloc и D3D12ConfigureVirtualMemoryX
        </p>
      </header>
      <div className="flex flex-col md:flex-row">
        <nav className="flex gap-1 overflow-x-auto border-b border-slate-800 p-3 md:w-64 md:flex-col md:border-b-0 md:border-r">
          {FILES.map((f, i) => (
            <button
              key={f.path}
              onClick={() => setActive(i)}
              className={`whitespace-nowrap rounded-md px-3 py-2 text-left font-mono text-sm transition ${
                i === active ? "bg-indigo-600 text-white" : "text-slate-300 hover:bg-slate-800"
              }`}
            >
              {f.path}
            </button>
          ))}
        </nav>
        <main className="min-w-0 flex-1 p-4">
          <div className="mb-2 flex items-center justify-between">
            <span className="font-mono text-sm text-slate-400">
              {file.path} · {file.body.split("\n").length} строк
            </span>
            <button
              onClick={copy}
              className="rounded-md bg-slate-800 px-3 py-1 text-sm hover:bg-slate-700"
            >
              {copied ? "Скопировано" : "Копировать"}
            </button>
          </div>
          <pre className="max-h-[80vh] overflow-auto rounded-lg border border-slate-800 bg-slate-900 p-4 text-xs leading-relaxed">
            <code>{file.body}</code>
          </pre>
        </main>
      </div>
    </div>
  );
}
