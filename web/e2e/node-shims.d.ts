// Declaraciones mínimas de Node para los ficheros de la E2E, que se ejecutan
// con el runtime de Node pero no forman parte del bundle de la interfaz.
// Solo cubren las APIs que usan el arnés y el spec; el resto sigue sin tipos.

declare const process: {
  env: Record<string, string | undefined>;
  platform: string;
};

declare namespace NodeJS {
  interface ProcessEnv extends Record<string, string | undefined> {}
}

declare module "node:child_process" {
  export function execFile(
    command: string,
    args: string[],
    options: unknown,
    callback: (error: Error | null, stdout: string, stderr: string) => void,
  ): void;
  export function spawnSync(
    command: string,
    args: string[],
    options: { encoding: "utf8" },
  ): { stdout: string; stderr: string; status: number | null };
  export function spawnSync(
    command: string,
    args: string[],
    options: { maxBuffer: number },
  ): { stdout: Buffer; status: number | null };
}

/** Los métodos de `Buffer` que se usan sobre muestras de 16 bits. */
interface Buffer {
  readonly length: number;
  indexOf(text: string): number;
  readInt16LE(offset: number): number;
  writeInt16LE(value: number, offset: number): number;
}

declare module "node:fs" {
  export function copyFileSync(src: string, dest: string): void;
  export function existsSync(path: string): boolean;
  export function mkdtempSync(prefix: string): string;
  export function readFileSync(path: string): Buffer;
  export function readFileSync(path: string, encoding: string): string;
  export function readdirSync(path: string): string[];
  export function rmSync(path: string, options: unknown): void;
  export function writeFileSync(path: string, data: Buffer): void;
}

declare module "node:os" {
  export function tmpdir(): string;
}

declare module "node:path" {
  export function dirname(path: string): string;
  export function join(...paths: string[]): string;
  export function resolve(...paths: string[]): string;
}

declare module "node:url" {
  export function fileURLToPath(url: string): string;
}

declare module "node:util" {
  export function promisify(fn: any): any;
}
