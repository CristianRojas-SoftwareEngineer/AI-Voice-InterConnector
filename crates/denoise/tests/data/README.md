# Datos de test

Vectores PCM16 deterministas para `test_golden` y las pruebas de archivos.

## Generación

Los vectores del par de 3 s y del par de 65 s se generan con
`examples/gen_vectors.rs`, que necesita las fuentes
`spanish_street_*`/`spanish_subway_*` del conjunto de evaluación:

```bash
cargo run --release --example gen_vectors -- <dir_eval>
```

donde `<dir_eval>` contiene `Clean/` y `Noisy/` del conjunto de evaluación de
DPDFNet (`Ceva-IP/DPDFNet_EvalSet`, Apache 2.0). Sin argumentos, el mismo comando
regenera solo las referencias sobre los pares ya congelados, sin necesitar el
conjunto de evaluación. Nunca se generan en `cargo test` ni CI: los archivos
están congelados.

## Modelo

Las referencias son la voz limpia que da el limpiador de este crate con el modelo
fijado, `dpdfnet2_48khz_hr` (Ceva-IP/DPDFNet, Apache 2.0) con las matrices en
16 bits. Se regeneran al cambiar de modelo o el limpiador. La prueba exige una
paridad de 60 dB, que cubre el redondeo de cada procesador: el modelo amplifica
las diferencias, y alterar su entrada en la séptima cifra decimal lo aleja de sí
mismo otro tanto en los tramos más débiles.

## Archivos

- `voz_clean.wav` - voz real 3s, SR 48k, mono PCM16 (ventana de máxima energía)
- `voz_noisy.wav` - `voz_clean.wav` + ruido a SNR 0 dB
- `referencia_dpdfnet.wav` - salida del limpiador sobre `voz_noisy.wav`
- `voz65s_clean.wav` - voz real 65s, SR 48k, mono PCM16
- `voz65s_noisy.wav` - `voz65s_clean.wav` + ruido a SNR 10 dB
- `referencia65s_dpdfnet.wav` - salida del limpiador sobre `voz65s_noisy.wav`
