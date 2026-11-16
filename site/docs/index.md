+++
title = "Build InLights products on Floor"
description = "Floor runs a product's backend, its devices, files, messages and sign-in, so a product team writes only its own logic."
+++

A product's backend is a Rust crate: its files are its routes, its MQTT handlers and its jobs. Floor builds it, runs it in a sandbox next to the product's database, hands it requests and device events, and swaps versions without dropping any. Start with a backend; ship it with one command.
