// Acceso a la cámara y al micrófono: por qué falló y qué permiso hay.

import { useEffect, useState } from "preact/hooks";

/** Motivo por el que no se pudieron abrir la cámara y el micrófono. */
export type DeviceProblem = "blocked" | "dismissed" | "system" | "missing" | "busy" | "unknown";

/**
 * Micrófono sin los procesos de sonido del navegador: el ruido lo quita el
 * servicio, y limpiar dos veces deforma la voz.
 */
export const UNPROCESSED_AUDIO: MediaTrackConstraints = {
  echoCancellation: false,
  noiseSuppression: false,
  autoGainControl: false,
};

export type Device = "camera" | "microphone";

export interface DevicePermission {
  /** `denied` si el navegador ya no volverá a preguntar por alguno de los dos. */
  state: "granted" | "prompt" | "denied";
  /** Los que el navegador tiene bloqueados. */
  blocked: Device[];
}

const DEVICES: Device[] = ["camera", "microphone"];

/** Consulta cada permiso, en el orden de `DEVICES`. */
type Query = () => Promise<PermissionStatus[]>;

const queryDevices: Query = () =>
  Promise.all(
    DEVICES.map((name) => navigator.permissions.query({ name: name as PermissionName })),
  );

/** Reúne el estado de los dos permisos, en el orden de `DEVICES`. */
export function combine(statuses: PermissionStatus[]): DevicePermission {
  const blocked = DEVICES.filter((_, index) => statuses[index]?.state === "denied");
  if (blocked.length > 0) return { state: "denied", blocked };
  const granted = statuses.every((status) => status.state === "granted");
  return { state: granted ? "granted" : "prompt", blocked };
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
    return combine(await query()).state === "denied" ? "blocked" : "dismissed";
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
