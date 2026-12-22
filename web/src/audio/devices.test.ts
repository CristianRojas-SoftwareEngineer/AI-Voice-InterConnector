// Motivos por los que no se abren la cámara y el micrófono.

import { describe, expect, it } from "vitest";
import { deviceProblem } from "./devices";

const states =
  (...values: string[]) =>
  async () =>
    values.map((state) => ({ state }) as PermissionStatus);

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
