// 느리거나, 새거나, 뚫리는 화면 코드
import { useEffect, useState } from "react";

type Row = { id: string; html: string; size: number };

export function Panel({ rows, open }: { rows: Row[]; open: boolean }) {
  if (!open) return null;
  const [width, setWidth] = useState(0);
  if (rows.length > 3) {
    useEffect(() => setWidth(1), []); // 기대: OddCondition
  }
  useEffect(() => {
    window.addEventListener("resize", () => setWidth(window.innerWidth)); // 기대: LeakPath
  }, []);
  return <div style={{ width }} dangerouslySetInnerHTML={{ __html: rows[0].html }} />; // 기대: WebTaint
}

export function show(el: HTMLElement, text: string): void {
  el.innerHTML = "<b>" + text + "</b>"; // 기대: WebTaint
}

export function collect(rows: Row[]): string[] {
  let ids: string[] = [];
  for (const r of rows) {
    ids = [...ids, r.id]; // 기대: Quadratic
  }
  return ids;
}

export function index(rows: Row[]): Record<string, Row> {
  return rows.reduce((acc, r) => ({ ...acc, [r.id]: r }), {}); // 기대: Quadratic
}

export function unique(rows: Row[]): string[] {
  const seen: string[] = [];
  for (const r of rows) {
    if (!seen.includes(r.id)) seen.push(r.id); // 기대: Quadratic
  }
  return seen;
}

export function digits(rows: Row[]): number {
  let n = 0;
  for (const r of rows) {
    const re = new RegExp("^[0-9]+$"); // 기대: LoopWaste
    if (re.test(r.id)) n += 1;
  }
  return n;
}

export function copy(row: Row): Row {
  return JSON.parse(JSON.stringify(row)); // 기대: CopyCost
}

export function equalize(items: HTMLElement[], box: HTMLElement): void {
  for (const it of items) {
    it.style.width = box.offsetWidth + "px"; // 기대: LoopWaste
  }
}

export function Filters({ rows }: { rows: Row[] }) {
  const [picked, setPicked] = useState<string[]>([]);
  useEffect(() => {
    const on = () => setPicked([]);
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", () => setPicked([])); // 기대: LeakPath
  }, []);
  function add(id: string) {
    picked.push(id); // 기대: SharedDefault
    setPicked(picked);
  }
  return <ul onClick={() => add("a")}>{rows.length && <li>{picked.join()}</li>}</ul>; // 기대: OddCondition
}

export function follow(): void {
  const next = new URLSearchParams(window.location.search).get("next");
  if (next) window.location.href = next; // 기대: WebTaint
}

export function owner(row: Row | undefined): string {
  const o = row?.html;
  const mark = "by ";
  return mark + o.trim(); // 기대: NullDeref
}
