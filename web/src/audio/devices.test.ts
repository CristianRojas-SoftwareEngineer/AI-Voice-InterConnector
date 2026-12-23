// Motivos por los que no se abren la cámara y el micrófono.

import { describe, expect, it } from "vitest";
import { combine, deviceProblem } from "./devices";

const statuses = (...values: string[]) => values.map((state) => ({ state }) as PermissionStatus);

const states =
  (...values: string[]) =>
  async () =>
    statuses(...values);

describe("combine", () => {
  it("dice cuál de los dos está bloqueado", () => {
    expect(combine(statuses("denied", "granted"))).toEqual({
      state: "denied",
      blocked: ["camera"],
    });
    expect(combine(statuses("prompt", "denied"))).toEqual({
      state: "denied",
      blocked: ["microphone"],
    });
    expect(combine(statuses("denied", "denied"))).toEqual({
      state: "denied",
      blocked: ["camera", "microphone"],
    });
  });

  it("solo está concedido si lo están los dos", () => {
    expect(combine(statuses("granted", "granted"))).toEqual({ state: "granted", blocked: [] });
    expect(combine(statuses("granted", "prompt"))).toEqual({ state: "prompt", blocked: [] });
  });
});

describe("deviceProblem", () => {
  it("distingue el bloqueo de haber cerrado la pregunta", async () => {
    const denied = { name: "NotAllowedError", message: "Permission denied" };
    expect(await deviceProblem(denied, states("denied", "granted"))).toBe("blocked");
    expect(await deviceProblem(denied, states("prompt", "granted"))).toBe("dismissed");
  });

  it("reconoce el bloqueo del sistema, la falta de dispositivo y el uso por otro programa", async () => {
    const query = states("granted", "granted");
    expect(
      await deviceProblem(
        { name: "NotAllowedError", message: "Permission denied by system" },
        query,
      ),
    ).toBe("system");
    expect(await deviceProblem({ name: "NotFoundError" }, query)).toBe("missing");
    expect(await deviceProblem({ name: "NotReadableError" }, query)).toBe("busy");
    expect(await deviceProblem(new Error("otro"), query)).toBe("unknown");
  });

  it("da los pasos de desbloqueo si no puede consultar el permiso", async () => {
    const failing = async () => {
      throw new Error("sin consulta");
    };
    expect(await deviceProblem({ name: "NotAllowedError" }, failing)).toBe("blocked");
  });
});
