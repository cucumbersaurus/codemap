// bad_view.tsx 와 비슷하지만 괜찮은 코드
import { useEffect, useMemo, useState } from "react";
import DOMPurify from "dompurify";

type Row = { id: string; html: string; size: number };

const DIGITS = /^[0-9]+$/;

export function Panel({ rows, open }: { rows: Row[]; open: boolean }) {
  const [width, setWidth] = useState(0);
  const sum = useMemo(() => rows.reduce((a, r) => a + r.size, 0), [rows]);
  useEffect(() => {
    const on = () => setWidth(window.innerWidth);
    window.addEventListener("resize", on);
    return () => window.removeEventListener("resize", on);
  }, []);
  if (!open) return null;
  return (
    <div style={{ width }}>
      <i dangerouslySetInnerHTML={{ __html: DOMPurify.sanitize(rows[0].html) }} />
      {sum > 0 && <b>{sum}</b>}
    </div>
  );
}

export function show(el: HTMLElement, text: string): void {
  el.innerHTML = "";
  el.textContent = text;
}

export function collect(rows: Row[]): string[] {
  const ids: string[] = [];
  for (const r of rows) {
    ids.push(r.id);
  }
  return [...ids, "끝"];
}

export function index(rows: Row[]): Map<string, Row> {
  return new Map(rows.map((r) => [r.id, r]));
}

export function unique(rows: Row[]): string[] {
  const seen = new Set<string>();
  for (const r of rows) {
    if (!seen.has(r.id)) seen.add(r.id);
    if (["a", "b"].includes(r.id)) seen.delete(r.id);
  }
  return [...seen];
}

export function digits(rows: Row[]): number {
  return rows.filter((r) => DIGITS.test(r.id)).length;
}

export function copy(row: Row): Row {
  return structuredClone(row);
}

export function equalize(items: HTMLElement[], box: HTMLElement): void {
  const w = box.offsetWidth;
  for (const it of items) {
    it.style.width = w + "px";
  }
}

export function Filters({ rows }: { rows: Row[] }) {
  const [picked, setPicked] = useState<string[]>([]);
  useEffect(() => {
    const on = () => setPicked([]);
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, []);
  const add = (id: string) => setPicked([...picked, id]);
  return <ul onClick={() => add("a")}>{rows.length > 0 && <li>{picked.join()}</li>}</ul>;
}

export function follow(): void {
  const next = new URLSearchParams(window.location.search).get("next");
  if (next && next.startsWith("/")) window.location.href = next;
}

export function owner(row: Row | undefined, rows: Row[] | undefined): string {
  const o = row?.html;
  if (!o) return "";
  const same = rows?.find((r) => r.id === rows[0].id)?.id ?? "";
  return o.trim() + same;
}
