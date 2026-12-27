// bad_server.ts 와 비슷하지만 괜찮은 코드
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import express, { type Request, type Response } from "express";

const app = express();
const API_TOKEN = process.env.API_TOKEN ?? "";
const PASSWORD_FIELD = "password";
const HOSTS = new Set(["api.example.com"]);

interface User {
  id: number;
  name: string;
  tags: string[];
}

function version(text: string): string | undefined {
  return text.match(/v(\d+)/)?.[1];
}

function major(text: string): string {
  const m = text.match(/(\d+)/);
  if (!m) return "0";
  return m[1];
}

function pick(users: User[], id: number): string {
  const user = users.find((u) => u.id === id);
  if (user === undefined) throw new Error("없음");
  return user.name;
}

function find(users: User[], name: string): User | null {
  for (const u of users) {
    if (u.name === name) return u;
  }
  return null;
}

function tagsOf(users: User[], name: string): number {
  const user = find(users, name);
  return user ? user.tags.length : 0;
}

function first(users: User[], name: string): string {
  const user = find(users, name);
  return user?.name ?? "";
}

async function save(user: User): Promise<void> {
  await fs.promises.writeFile("/tmp/user.json", JSON.stringify(user));
}

async function saveAll(users: User[]): Promise<void> {
  await save(users[0]);
  await Promise.all(users.map(async (u) => save(u)));
  save(users[1]).catch((e) => console.error(e));
  void save(users[2]);
}

function quiet(file: string): string {
  try {
    return fs.readFileSync(file, "utf8");
  } catch {
    // 파일이 없으면 빈 설정으로 시작한다.
  }
  return "";
}

function makeToken(): string {
  return crypto.randomBytes(16).toString("hex");
}

function jitter(ms: number): number {
  const delay = ms * (1 + Math.random());
  return delay;
}

function etag(body: string): string {
  return crypto.createHash("md5").update(body).digest("hex");
}

app.get("/file", (req: Request, res: Response) => {
  const name = path.basename(String(req.query.name));
  res.send(fs.readFileSync(path.join("files", name)));
});

app.get("/hello", (req: Request, res: Response) => {
  res.json({ name: req.query.name });
});

app.get("/proxy", async (req: Request, res: Response) => {
  const target = new URL(req.query.url as string);
  if (!HOSTS.has(target.hostname)) {
    res.status(400).end();
    return;
  }
  const r = await fetch(target);
  res.json(await r.json());
});

app.get("/user/:id", async (req: Request, res: Response) => {
  const id = Number(req.params.id);
  const r = await fetch(`https://api.example.com/users/${id}`);
  res.json(await r.json());
});

function kind(code: number): string {
  let out = "";
  switch (code) {
    case 0:
    case 1:
      out = "작음";
      break;
    case 2:
      out = "보통";
    // falls through
    case 3:
      out += "!";
      break;
    default:
      return "모름";
  }
  return out;
}

function compare(x: number, list: number[], key: string, box: object): boolean {
  if (Number.isNaN(x)) return false;
  if (list.length === 0) return false;
  if (typeof x === "number" && !(key in box)) return false;
  return Math.abs(x - 0.1) < 1e-9 || x === 0.5;
}

function largest(): number {
  const sizes = [1, 10, 9, 200];
  sizes.sort((a, b) => b - a);
  const names = ["b", "a"];
  names.sort();
  return sizes[0] + names.length;
}

function grid(): number[][] {
  const zeros = Array(3).fill(0);
  return zeros.map(() => []);
}

function later(): void {
  for (let i = 0; i < 3; i++) {
    setTimeout(() => console.log(i), 10);
  }
}

function prune(users: User[]): User[] {
  for (const u of users) {
    if (u.id < 0) {
      users.splice(users.indexOf(u), 1);
      break;
    }
  }
  const queue = [users[0]];
  for (const u of queue) {
    if (u.tags.length > 3) queue.push(users[1]);
  }
  return users.filter((u) => u.id >= 0);
}

const DEFAULTS = { columns: ["id"] };

function options(extra: string[]) {
  const o = { columns: [...DEFAULTS.columns] };
  o.columns.push(...extra);
  return o;
}

async function move(pool: any, id: string): Promise<void> {
  const client = await pool.connect();
  try {
    await client.query("UPDATE t SET a = 1 WHERE id = $1", [id]);
  } finally {
    client.release();
  }
}

async function label(db: any, id: string): Promise<string> {
  const user = await db.users.findOne({ id });
  return user ? user.name : "";
}

app.post("/warm", async (req: any, res: any) => {
  try {
    await label(req.db, "1");
  } catch (e) {
    console.warn("warm failed", e);
  }
  res.end();
});

export { API_TOKEN, PASSWORD_FIELD, jitter, etag };
