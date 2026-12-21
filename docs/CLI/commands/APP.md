# `app` — abrir la interfaz gráfica

`app` arranca el daemon si hace falta (o lo reutiliza si ya responde) y abre
la interfaz gráfica en el navegador predeterminado. Es el único comando que
abre una interfaz web; cerrar la pestaña no detiene el daemon, que se para
con `daemon stop`.

Implementación: `handle_app` (`src/main.rs`), que comparte con
`daemon start` la secuencia `start_or_reuse_daemon` (cabecera, fases y
cierre por stderr, con la revalidación con reclamo matar-y-rearrancar), pero
no comparte su payload: cada comando emite el suyo. El candado de ciclo de
vida se conserva durante toda la invocación, porque el daemon es la parte de
la interfaz que vive fuera del proceso.

---

## Superficie CLI

```
ai-voice-interconnector app [--json]
```

| Flag | Tipo | Default | Descripción |
|---|---|---|---|
| `--json` | flag global | `false` | Emite JSON legible por máquina en stdout |

`app` es una variante sin campos del enum `Commands` (`src/main.rs`): no
tiene subcomandos ni flags propios. En una compilación sin la feature `app`
el comando sigue en el vocabulario, pero el binario no lleva la interfaz
incrustada y falla con `app_unsupported` (salida 1) indicando que hace falta
una compilación que la incluya.

## Despacho

`handle_app` (con la feature `app`):

1. Arranca o reutiliza el daemon con la secuencia de `daemon start`
   (`start_or_reuse_daemon(false, 3, "default")`): exige los modelos
   provisionados, clasifica el daemon registrado y, si está degradado, lo
   reclama con la parada unificada antes de rearrancar.
2. Compone la dirección `http://<addr>/app/` con la dirección real del
   daemon —la resuelta del pidfile tras el arranque, así un puerto efímero
   (`AVI_DAEMON_PORT=0`) abre la dirección correcta—.
3. Abre esa dirección con el lanzador del sistema
   (`avi_process::open_url`). Si no puede abrir el navegador, sale con
   `browser_unavailable` (salida 1) y el detalle nombra la dirección para
   abrirla a mano; el daemon queda en marcha.
4. Con `--json` emite el payload de abajo; sin él, la única salida visible
   es la del arranque del daemon por stderr.

## Contrato `--json`

Salida real, con `schema_version` inyectado por el emisor:

```json
{
  "schema_version": "7",
  "status": "opened",
  "url": "http://127.0.0.1:8765/app/",
  "daemon": "started",
  "pid": 7320
}
```

| Clave | Significado |
|---|---|
| `status` | Siempre `"opened"` en éxito: la interfaz quedó servida y el navegador recibió la dirección |
| `url` | Dirección de la interfaz en el daemon (`http://<addr>/app/`) |
| `daemon` | `"started"` si este comando arrancó el daemon, `"already_running"` si ya estaba en servicio |
| `pid` | PID del daemon que sirve la interfaz |

## Códigos de error

| `reason` | Exit | Cuándo |
|---|---|---|
| `browser_unavailable` | 1 | No se pudo abrir el navegador predeterminado; el detalle da la dirección para abrirla a mano |
| `app_unsupported` | 1 | Binario sin la feature `app`: no lleva la interfaz incrustada |
| `model_missing` | 4 | Falta un modelo obligatorio para arrancar el daemon: ejecuta `setup` |
| `daemon_unreachable` | 5 | El daemon arrancado no respondió en su plazo |
| `port_in_use` | 6 | El puerto del daemon está ocupado |
| `daemon_stop_failed` | 16 | Había restos de un daemon degradado y no se pudieron reclamar |

## Ejemplos

```bash
ai-voice-interconnector app            # arranca (o reutiliza) el daemon y abre el navegador
ai-voice-interconnector --json app     # payload legible por máquina
```
