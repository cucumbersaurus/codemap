// 죽거나, 섞이거나, 뚫리는 서버 코드
import crypto from "node:crypto";
import fs from "node:fs";
import https from "node:https";
import express, { type Request, type Response } from "express";

const app = express();
const API_TOKEN = "q8Zt3vLx0PfRw7KdYb2N"; // 기대: HardSecret
const agent = new https.Agent({ rejectUnauthorized: false }); // 기대: WeakSecurity

interface User {
  id: number;
  name: string;
  tags: string[];
}

function version(text: string): string {
  return text.match(/v(\d+)/)[1]; // 기대: NullDeref
}

function pick(users: User[], id: number): string {
  const user = users.find((u) => u.id === id);
  return user.name; // 기대: NullDeref
}

function sure(users: User[], id: number): string {
  return users.find((u) => u.id === id)!.name; // 기대: NullDeref
}

function load(users: User[], name: string): User | null {
  for (const u of users) {
    if (u.name === name) return u;
  }
  return null;
}

function tagsOf(users: User[], name: string): number {
  const user = load(users, name);
  return user.tags.length; // 기대: NullDeref
}

async function save(user: User): Promise<void> {
  await fs.promises.writeFile("/tmp/user.json", JSON.stringify(user));
}

function saveAll(users: User[]): void {
  save(users[0]); // 기대: IgnoredResult
  users.forEach(async (u) => { // 기대: IgnoredResult
    await save(u);
  });
}

function wait(): Promise<number> {
  return new Promise(async (resolve) => { // 기대: IgnoredResult
    resolve(await Promise.resolve(1));
  });
}

function quiet(path: string): string {
  try {
    return fs.readFileSync(path, "utf8");
  } catch (e) {} // 기대: Swallowed
  return "";
}

function makeToken(): string {
  const token = Math.random().toString(36).slice(2); // 기대: WeakSecurity
  return token;
}

function hashPassword(password: string): string {
  return crypto.createHash("md5").update(password).digest("hex"); // 기대: WeakSecurity
}

app.get("/file", (req: Request, res: Response) => {
  const name = req.query.name as string;
  res.send(fs.readFileSync("./files/" + name)); // 기대: WebTaint
});

app.get("/hello", (req: Request, res: Response) => {
  res.send(`<h1>${req.query.name}</h1>`); // 기대: WebTaint
});

app.get("/proxy", async (req: Request, res: Response) => {
  const target = req.query.url as string;
  const r = await fetch(target); // 기대: WebTaint
  res.json(await r.json());
});

app.get("/next", (req: Request, res: Response) => {
  res.redirect(req.query.next as string); // 기대: WebTaint
});

function kind(code: number): string {
  let out = "";
  switch (code) {
    case 1:
      out = "작음"; // 기대: Fallthrough
    case 2:
      out = "보통";
      break;
    default:
      out = "모름";
  }
  return out;
}

function compare(x: number, list: number[], key: string, box: object): boolean {
  if (x === NaN) return false; // 기대: OddCondition
  if (list === []) return false; // 기대: OddCondition
  if (typeof x === "nubmer") return false; // 기대: OddCondition
  if (!key in box) return false; // 기대: OddCondition
  if (x === x) return false; // 기대: OddCondition
  return x === 0.1; // 기대: OddCondition
}

function largest(): number {
  const sizes = [1, 10, 9, 200];
  sizes.sort(); // 기대: OddCondition
  return sizes[0];
}

function clean(name: string): string {
  name.trim(); // 기대: IgnoredResult
  return name;
}

function grid(): number[][] {
  return Array(3).fill([]); // 기대: SharedDefault
}

function later(): void {
  for (var i = 0; i < 3; i++) {
    setTimeout(() => console.log(i), 10); // 기대: SharedDefault
  }
}

function total(xs: number[]): number {
  let sum = 0;
  for (let i = 0; i <= xs.length; i++) {
    sum += xs[i]; // 기대: Bounds
  }
  return sum;
}

function prune(users: User[]): void {
  for (const u of users) {
    if (u.id < 0) users.splice(users.indexOf(u), 1); // 기대: LoopMutation
  }
}

function open(path: string, read: boolean, write: boolean, append: boolean): string { // 기대: BoolParams
  return path + read + write + append;
}

const DEFAULTS = { columns: ["id"] };

function options(extra: string[]) {
  const o = DEFAULTS;
  o.columns.push(...extra); // 기대: SharedDefault
  return o;
}

async function move(pool: any, id: string): Promise<void> {
  const client = await pool.connect(); // 기대: LeakPath
  await client.query("UPDATE t SET a = 1 WHERE id = $1", [id]);
  client.query("COMMIT"); // 기대: IgnoredResult
  client.release();
}

async function label(db: any, id: string): Promise<string> {
  const user = await db.users.findOne({ id });
  return user.name; // 기대: NullDeref
}

app.post("/warm", async (req: any, res: any) => {
  try {
    await label(req.db, "1");
  } catch (e) {} // 기대: Swallowed
  res.end();
});
// @ts-nocheck 기대: DebtNote
