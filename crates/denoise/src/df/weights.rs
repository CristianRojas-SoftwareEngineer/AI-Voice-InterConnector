// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `df::weights` — Lectura de los pesos de un archivo `safetensors`.
//!
//! El archivo son ocho bytes con el tamaño de la cabecera, una cabecera JSON con
//! el nombre, la precisión, la forma y la posición de cada tensor, y los datos.

use serde::Deserialize;
use std::collections::HashMap;

/// De dónde salen los pesos de la red.
pub trait Tensors {
    /// Tensor de 16 bits, sin convertir.
    fn half(&self, name: &str, shape: &[usize]) -> Result<Vec<u16>, String>;
    /// Tensor de 32 bits.
    fn full(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String>;
}

/// Archivo de pesos ya leído.
pub struct WeightsFile {
    header: Header,
    data: Vec<u8>,
}

#[derive(Deserialize)]
struct Header {
    #[serde(rename = "__metadata__", default)]
    metadata: HashMap<String, String>,
    #[serde(flatten)]
    tensors: HashMap<String, Entry>,
}

#[derive(Deserialize)]
struct Entry {
    dtype: String,
    shape: Vec<usize>,
    data_offsets: (usize, usize),
}

impl WeightsFile {
    pub fn parse(file: &[u8]) -> Result<Self, String> {
        let truncated = || "el archivo está incompleto".to_string();
        let (size, rest) = file.split_first_chunk().ok_or_else(truncated)?;
        let size = usize::try_from(u64::from_le_bytes(*size)).map_err(|_| truncated())?;
        let (header, data) = rest.split_at_checked(size).ok_or_else(truncated)?;
        let header: Header = serde_json::from_slice(header)
            .map_err(|e| format!("la cabecera del archivo no es válida: {e}"))?;
        if header
            .tensors
            .values()
            .any(|t| t.data_offsets.1 > data.len())
        {
            return Err(truncated());
        }
        Ok(Self {
            header,
            data: data.to_vec(),
        })
    }

    /// Comprueba que el dato `key` del archivo vale `expected`.
    pub fn expect(&self, key: &str, expected: usize) -> Result<(), String> {
        match self.header.metadata.get(key) {
            Some(found) if *found == expected.to_string() => Ok(()),
            Some(found) => Err(format!("'{key}' vale {found} y se esperaba {expected}")),
            None => Err(format!("falta el dato '{key}'")),
        }
    }

    /// Bytes del tensor `name`, que debe tener esa forma y esa precisión.
    fn bytes(&self, name: &str, shape: &[usize], dtype: &str) -> Result<&[u8], String> {
        let tensor = self
            .header
            .tensors
            .get(name)
            .ok_or_else(|| format!("falta el tensor '{name}'"))?;
        if tensor.dtype != dtype || tensor.shape != shape {
            return Err(format!(
                "el tensor '{name}' es {} {:?} y se esperaba {dtype} {shape:?}",
                tensor.dtype, tensor.shape
            ));
        }
        let (start, end) = tensor.data_offsets;
        let width = if dtype == "F16" { 2 } else { 4 };
        self.data
            .get(start..end)
            .filter(|bytes| bytes.len() == shape.iter().product::<usize>() * width)
            .ok_or_else(|| format!("los datos del tensor '{name}' no tienen el tamaño declarado"))
    }
}

impl Tensors for WeightsFile {
    fn half(&self, name: &str, shape: &[usize]) -> Result<Vec<u16>, String> {
        let (values, _) = self.bytes(name, shape, "F16")?.as_chunks();
        Ok(values.iter().copied().map(u16::from_le_bytes).collect())
    }

    fn full(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, String> {
        let (values, _) = self.bytes(name, shape, "F32")?.as_chunks();
        Ok(values.iter().copied().map(f32::from_le_bytes).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Archivo con dos tensores, `a` de 16 bits y `b` de 32, y el dato `n_fft`.
    fn file() -> Vec<u8> {
        let header = br#"{"__metadata__":{"n_fft":"960"},"a":{"dtype":"F16","shape":[2,1],"data_offsets":[0,4]},"b":{"dtype":"F32","shape":[1],"data_offsets":[4,8]}}"#;
        let mut file = (header.len() as u64).to_le_bytes().to_vec();
        file.extend(header);
        file.extend([0x00, 0x3c, 0x00, 0xc0]);
        file.extend(1.5_f32.to_le_bytes());
        file
    }

    #[test]
    fn tensors_and_metadata_are_read() {
        let weights = WeightsFile::parse(&file()).unwrap();
        assert_eq!(weights.half("a", &[2, 1]).unwrap(), [0x3c00, 0xc000]);
        assert_eq!(weights.full("b", &[1]).unwrap(), [1.5]);
        weights.expect("n_fft", 960).unwrap();
    }

    /// Cortado por cualquier sitio, el archivo se rechaza.
    #[test]
    fn a_truncated_file_is_rejected() {
        let file = file();
        for size in 0..file.len() {
            assert!(WeightsFile::parse(&file[..size]).is_err(), "{size} bytes");
        }
    }

    #[test]
    fn errors_name_what_is_wrong() {
        let weights = WeightsFile::parse(&file()).unwrap();
        let missing = weights.half("c", &[1]).unwrap_err();
        assert_eq!(missing, "falta el tensor 'c'");
        let shape = weights.half("a", &[3, 1]).unwrap_err();
        assert_eq!(
            shape,
            "el tensor 'a' es F16 [2, 1] y se esperaba F16 [3, 1]"
        );
        let precision = weights.full("a", &[2, 1]).unwrap_err();
        assert_eq!(
            precision,
            "el tensor 'a' es F16 [2, 1] y se esperaba F32 [2, 1]"
        );
        let value = weights.expect("n_fft", 512).unwrap_err();
        assert_eq!(value, "'n_fft' vale 960 y se esperaba 512");
        let key = weights.expect("sample_rate", 48_000).unwrap_err();
        assert_eq!(key, "falta el dato 'sample_rate'");
    }

    /// Un tensor que declara más bytes de los que ocupa su forma no se lee.
    #[test]
    fn data_must_match_the_declared_shape() {
        let text = String::from_utf8_lossy(&file()[8..]).into_owned();
        let header = text[..=text.rfind('}').unwrap()].replace("[4,8]", "[0,8]");
        let mut file = (header.len() as u64).to_le_bytes().to_vec();
        file.extend(header.as_bytes());
        file.extend([0; 8]);
        let error = WeightsFile::parse(&file)
            .unwrap()
            .full("b", &[1])
            .unwrap_err();
        assert_eq!(
            error,
            "los datos del tensor 'b' no tienen el tamaño declarado"
        );
    }
}
