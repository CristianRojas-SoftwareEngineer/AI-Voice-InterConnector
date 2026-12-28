// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Daemon señuelo de las pruebas del binario: impide que una orden lanzada en un
//! sandbox alcance el daemon o los motores del usuario. Lo declaran con
//! `#[path = "support/decoy_daemon.rs"] mod decoy_daemon;`.

use std::path::Path;

/// Puerto TCP de `127.0.0.1` reservado sin oyente: un socket enlazado sobre el
/// que nunca se llama a `listen`. Mientras la guarda viva, el SO no puede
/// asignar el puerto a otro proceso ni a otra prueba, y toda conexión a él se
/// rechaza.
pub struct DecoyPort {
    pub port: u16,
    _socket: tokio::net::TcpSocket,
}

impl DecoyPort {
    pub fn reserve() -> Self {
        let socket = tokio::net::TcpSocket::new_v4().expect("crear el socket del puerto señuelo");
        socket
            .bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("reservar el puerto señuelo");
        let port = socket
            .local_addr()
            .expect("dirección del puerto señuelo")
            .port();
        DecoyPort {
            port,
            _socket: socket,
        }
    }
}

/// Siembra en `data_dir` un `daemon.pid` señuelo: su dirección apunta a un
/// puerto reservado sin oyente durante toda la prueba y sus PID están fuera de
/// rango. Así una orden que consulte o detenga el daemon recibe un rechazo de
/// conexión, no cae a 127.0.0.1:8765 (el del usuario) ni barre por imagen los
/// `evolutivex-voice-engine` de la máquina, porque el `resident_pid` registrado no es 0.
///
/// Devuelve la guarda del puerto: el llamante la conserva mientras la prueba
/// use el señuelo, porque al soltarla el puerto queda libre para cualquiera.
///
/// Lleva todas las claves porque el esquema las exige: sin ellas el fichero es
/// ilegible y se descarta, así que la dirección señuela no desviaría nada y la
/// orden caería al puerto por defecto.
pub fn seed_decoy_daemon_pidfile(data_dir: &Path) -> DecoyPort {
    let decoy = DecoyPort::reserve();
    let dead_pid = u32::MAX - 1;
    let fake = serde_json::json!({ "start": "0", "image": "fake-identity.exe" });
    let content = serde_json::json!({
        "pid": dead_pid,
        "addr": format!("127.0.0.1:{}", decoy.port),
        "started_at": null,
        "resident_pid": dead_pid,
        "identity": fake,
        "resident_identity": fake,
        "resident_port": null,
    });
    std::fs::create_dir_all(data_dir).expect("crear directorio de datos");
    std::fs::write(data_dir.join("daemon.pid"), content.to_string())
        .expect("sembrar daemon.pid señuelo");
    decoy
}
