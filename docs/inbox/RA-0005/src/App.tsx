import { useMemo, useState } from "react";
import { marked } from "marked";

import answerMd from "../output/RQ-0005/RQ-0005_answer.md?raw";
import typedCommon from "../output/RQ-0005/src/typed_common.rs?raw";
import diagVeh from "../output/RQ-0005/src/diag_veh.rs?raw";
import typedGfxDevice from "../output/RQ-0005/src/typed_gfx_device.rs?raw";
import typedXmemPhys from "../output/RQ-0005/src/typed_xmem_phys.rs?raw";
import libRs from "../output/RQ-0005/src/lib.rs?raw";
import gfxExports from "../output/RQ-0005/exports/gfx_x.txt?raw";
import allocExports from "../output/RQ-0005/exports/alloc_shim.txt?raw";

type FileEntry = {
  id: string;
  path: string;
  group: "src" | "exports";
  role: "replace" | "new" | "merge" | "edit";
  note: string;
  content: string;
};

const FILES: FileEntry[] = [
  {
    id: "typed_common",
    path: "output/RQ-0005/src/typed_common.rs",
    group: "src",
    role: "replace",
    note: "Заменяет RA-0004-версию. Ledger вызовов, guarded-чтение памяти, Rq5Policy, алиас DLL. Свою подмену trace() сохраните.",
    content: typedCommon,
  },
  {
    id: "diag_veh",
    path: "output/RQ-0005/src/diag_veh.rs",
    group: "src",
    role: "replace",
    note: "Заменяет. VEH остаётся наблюдателем; дедупликация по стеку, регистры, байты кода, UEF-наблюдатель.",
    content: diagVeh,
  },
  {
    id: "typed_gfx_device",
    path: "output/RQ-0005/src/typed_gfx_device.rs",
    group: "src",
    role: "new",
    note: "Новый. D3D12XboxCreateDevice: fail / fail_null / tripwire / tripwire_log.",
    content: typedGfxDevice,
  },
  {
    id: "typed_xmem_phys",
    path: "output/RQ-0005/src/typed_xmem_phys.rs",
    group: "src",
    role: "new",
    note: "Новый. Четыре физических XMem-вызова: stub-идентичный FALSE + полное декодирование.",
    content: typedXmemPhys,
  },
  {
    id: "lib",
    path: "output/RQ-0005/src/lib.rs",
    group: "src",
    role: "merge",
    note: "Не заменяйте свой целиком: добавьте две строки pub mod.",
    content: libRs,
  },
  {
    id: "gfx_x",
    path: "output/RQ-0005/exports/gfx_x.txt",
    group: "exports",
    role: "edit",
    note: "Добавить 1 строку typed=. Старый stub-экспорт удалить.",
    content: gfxExports,
  },
  {
    id: "alloc_shim",
    path: "output/RQ-0005/exports/alloc_shim.txt",
    group: "exports",
    role: "edit",
    note: "Добавить 4 строки typed=. Старые stub-экспорты удалить.",
    content: allocExports,
  },
];

const ROLE_LABEL: Record<FileEntry["role"], { text: string; cls: string }> = {
  replace: { text: "ЗАМЕНИТЬ", cls: "text-amber-300 border-amber-700/60 bg-amber-950/40" },
  new: { text: "НОВЫЙ", cls: "text-emerald-300 border-emerald-700/60 bg-emerald-950/40" },
  merge: { text: "ДОБАВИТЬ 2 СТРОКИ", cls: "text-sky-300 border-sky-700/60 bg-sky-950/40" },
  edit: { text: "ДОБАВИТЬ СТРОКИ", cls: "text-sky-300 border-sky-700/60 bg-sky-950/40" },
};

function renderMarkdown(md: string): string {
  let html = marked.parse(md, { gfm: true, async: false }) as string;
  html = html.replace(/<table>/g, '<div class="tbl-wrap"><table>').replace(/<\/table>/g, "</table></div>");
  // Метки доверия → бейджи (код внутри <code> не трогаем).
  html = html.replace(/(<code[\s\S]*?<\/code>)|\b(MEASURED|HYPOTHESIS|PRECEDENT|UNKNOWN|DIAG-ONLY)\b/g, (m, code, word) =>
    code ? m : `<span class="tag tag-${word}">${word}</span>`,
  );
  return html;
}

function lineClass(line: string): string {
  const t = line.trimStart();
  if (t.startsWith("//!") || t.startsWith("///")) return "doc";
  if (t.startsWith("//") || t.startsWith("#")) return "cmt";
  return "";
}

function CodeView({ content }: { content: string }) {
  const lines = useMemo(() => content.replace(/\n$/, "").split("\n"), [content]);
  return (
    <pre className="code-view overflow-x-auto bg-[#0a0e13] py-3">
      {lines.map((l, i) => (
        <div key={i} className="whitespace-pre">
          <span className="ln">{i + 1}</span>
          <span className={lineClass(l)}>{l || " "}</span>
        </div>
      ))}
    </pre>
  );
}

function download(name: string, text: string) {
  const blob = new Blob([text], { type: "text/plain;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

function Badge({ ok, children }: { ok: boolean | null; children: React.ReactNode }) {
  const cls =
    ok === true
      ? "border-emerald-800/70 bg-emerald-950/40 text-emerald-300"
      : ok === false
        ? "border-red-800/70 bg-red-950/40 text-red-300"
        : "border-amber-800/70 bg-amber-950/40 text-amber-300";
  const dot = ok === true ? "bg-emerald-400" : ok === false ? "bg-red-400" : "bg-amber-400";
  return (
    <span className={`inline-flex items-center gap-1.5 rounded-md border px-2 py-1 text-xs ${cls}`}>
      <span className={`h-1.5 w-1.5 rounded-full ${dot}`} />
      {children}
    </span>
  );
}

export default function App() {
  const [view, setView] = useState<string>("answer");
  const [copied, setCopied] = useState<string | null>(null);
  const html = useMemo(() => renderMarkdown(answerMd), []);
  const file = FILES.find((f) => f.id === view) ?? null;

  const copy = async (id: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    setCopied(id);
    setTimeout(() => setCopied((c) => (c === id ? null : c)), 1500);
  };

  const navBtn = (id: string, label: string, sub?: string) => (
    <button
      key={id}
      onClick={() => {
        setView(id);
        window.scrollTo({ top: 0 });
      }}
      className={`shrink-0 rounded-lg border px-3 py-2 text-left transition lg:w-full ${
        view === id
          ? "border-sky-700/70 bg-sky-950/40 text-sky-100"
          : "border-transparent text-slate-300 hover:border-slate-700 hover:bg-slate-900/60"
      }`}
    >
      <div className="font-mono text-[13px]">{label}</div>
      {sub && <div className="mt-0.5 text-[11px] text-slate-500">{sub}</div>}
    </button>
  );

  return (
    <div className="min-h-screen">
      <header className="border-b border-slate-800/80 bg-[#0d131a]">
        <div className="mx-auto max-w-7xl px-4 py-5 sm:px-6">
          <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
            <span className="font-mono text-xs text-sky-400">bridge_core</span>
            <h1 className="text-xl font-semibold text-slate-50 sm:text-2xl">
              RQ-0005 — breakpoint <code className="font-mono text-sky-300">IMG+0x1d8e505</code> и следующий typed-контракт
            </h1>
          </div>
          <p className="mt-2 max-w-3xl text-sm text-slate-400">
            Разбор исключений, typed-wrapper'ы для <span className="font-mono text-slate-300">D3D12XboxCreateDevice</span> и четырёх
            физических XMem-вызовов, VEH и trace сохранены. Успех не имитируется; неизвестное помечено UNKNOWN.
          </p>
          <div className="mt-3 flex flex-wrap gap-2">
            <Badge ok={true}>cargo test (host): 38 passed</Badge>
            <Badge ok={true}>cargo check x86_64-pc-windows-msvc: без предупреждений</Badge>
            <Badge ok={true}>build.rs: 7 × /EXPORT найдены</Badge>
            <Badge ok={null}>на Windows не запускалось; MSVC-линковка не выполнялась</Badge>
          </div>
        </div>
      </header>

      <div className="mx-auto flex max-w-7xl flex-col gap-4 px-4 py-6 sm:px-6 lg:flex-row lg:gap-8">
        <nav className="lg:sticky lg:top-4 lg:h-fit lg:w-72 lg:shrink-0">
          <div className="flex gap-2 overflow-x-auto pb-2 lg:flex-col lg:overflow-visible lg:pb-0">
            {navBtn("answer", "Разбор и выводы", "§0–§9, эксперименты, UNKNOWN")}
            <div className="hidden px-3 pt-3 text-[11px] font-semibold uppercase tracking-wider text-slate-500 lg:block">
              src/
            </div>
            {FILES.filter((f) => f.group === "src").map((f) => navBtn(f.id, f.path.split("/").pop()!, ROLE_LABEL[f.role].text))}
            <div className="hidden px-3 pt-3 text-[11px] font-semibold uppercase tracking-wider text-slate-500 lg:block">
              exports/
            </div>
            {FILES.filter((f) => f.group === "exports").map((f) => navBtn(f.id, f.path.split("/").pop()!, ROLE_LABEL[f.role].text))}
          </div>
          <div className="mt-4 hidden rounded-lg border border-slate-800 bg-slate-900/40 p-3 text-xs leading-relaxed text-slate-400 lg:block">
            <div className="mb-1 font-semibold text-slate-300">Метки</div>
            <div className="flex flex-wrap gap-1.5">
              <span className="tag tag-MEASURED">MEASURED</span>
              <span className="tag tag-PRECEDENT">PRECEDENT</span>
              <span className="tag tag-HYPOTHESIS">HYPOTHESIS</span>
              <span className="tag tag-UNKNOWN">UNKNOWN</span>
              <span className="tag tag-DIAG-ONLY">DIAG-ONLY</span>
            </div>
          </div>
        </nav>

        <main className="min-w-0 flex-1">
          {view === "answer" && (
            <article className="md rounded-xl border border-slate-800 bg-[#0d131a] p-5 sm:p-8" dangerouslySetInnerHTML={{ __html: html }} />
          )}

          {file && (
            <section className="overflow-hidden rounded-xl border border-slate-800 bg-[#0d131a]">
              <div className="flex flex-wrap items-center gap-3 border-b border-slate-800 px-4 py-3">
                <div className="min-w-0 flex-1">
                  <div className="truncate font-mono text-sm text-slate-100">{file.path}</div>
                  <div className="mt-1 flex flex-wrap items-center gap-2 text-xs text-slate-500">
                    <span className={`rounded border px-1.5 py-0.5 font-semibold ${ROLE_LABEL[file.role].cls}`}>
                      {ROLE_LABEL[file.role].text}
                    </span>
                    <span>{file.content.split("\n").length - 1} строк</span>
                    <span>{(new Blob([file.content]).size / 1024).toFixed(1)} KiB</span>
                  </div>
                </div>
                <div className="flex gap-2">
                  <button
                    onClick={() => copy(file.id, file.content)}
                    className="rounded-md border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-200 transition hover:border-sky-600 hover:text-sky-200"
                  >
                    {copied === file.id ? "Скопировано ✓" : "Копировать"}
                  </button>
                  <button
                    onClick={() => download(file.path.split("/").pop()!, file.content)}
                    className="rounded-md border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-200 transition hover:border-sky-600 hover:text-sky-200"
                  >
                    Скачать
                  </button>
                </div>
              </div>
              <div className="border-b border-slate-800 bg-slate-900/40 px-4 py-2 text-xs text-slate-400">{file.note}</div>
              <CodeView content={file.content} />
            </section>
          )}
        </main>
      </div>

      <footer className="mx-auto max-w-7xl px-4 pb-10 pt-2 text-xs text-slate-600 sm:px-6">
        Нейтральные псевдонимы сохранены. Реальных имён, путей и ключей не запрашивалось и не использовалось.
      </footer>
    </div>
  );
}
