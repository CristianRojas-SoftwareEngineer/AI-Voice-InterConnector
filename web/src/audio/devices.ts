// Acceso a la cámara y al micrófono: por qué falló y qué permiso hay.

import { useEffect, useState } from "preact/hooks";

/** Motivo por el que no se pudieron abrir la cámara y el micrófono. */
export type DeviceProblem = "blocked" | "dismissed" | "system" | "missing" | "busy" | "unknown";

/** `denied` si el navegador ya no volverá a preguntar por alguno de los dos. */
export type DevicePermission = "granted" | "prompt" | "denied";

type Query = () => Promise<PermissionStatus[]>;

const queryDevices: Query = () =>
  Promise.all(
    ["camera", "microphone"].map((name) =>
      navigator.permissions.query({ name: name as PermissionName }),
    ),
  );

function combine(statuses: PermissionStatus[]): DevicePermission {
  if (statuses.some((status) => status.state === "denied")) return "denied";
  return statuses.every((status) => status.state === "granted") ? "granted" : "prompt";
}

/** Clasifica el error de `getUserMedia`. */
export async function deviceProblem(
  error: unknown,
  query: Query = queryDevices,
): Promise<DeviceProblem> {
  const { name, message } = (error ?? {}) as { name?: string; message?: string };
  if (name === "NotFoundError") return "missing";
  if (name === "NotReadableError") return "busy";
  if (name !== "NotAllowedError") return "unknown";
  // El navegador tiene permiso, pero el sistema operativo se lo niega a él.
  if (/system/i.test(message ?? "")) return "system";
  try {
    return combine(await query()) === "denied" ? "blocked" : "dismissed";
  } catch {
    return "blocked";
  }
}

/** Permiso vigente, al día aunque se cambie desde el navegador; `null` hasta conocerlo. */
export function useDevicePermission(): DevicePermission | null {
  const [permission, setPermission] = useState<DevicePermission | null>(null);

  useEffect(() => {
    let statuses: PermissionStatus[] = [];
    let cancelled = false;
    const update = () => setPermission(combine(statuses));
    queryDevices().then(
      (found) => {
        if (cancelled) return;
        statuses = found;
        for (const status of statuses) status.addEventListener("change", update);
        update();
      },
      () => {
        // Sin consulta de permisos se sabrá al abrir los dispositivos.
      },
    );
    return () => {
      cancelled = true;
      for (const status of statuses) status.removeEventListener("change", update);
    };
  }, []);

  return permission;
}
