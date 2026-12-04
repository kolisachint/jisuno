//! Speech recognition: the `AsrSession` trait, the Parakeet ONNX backend,
//! and the model registry with its download wizard and TLS trust setup.

pub mod download;
pub mod setup;
pub mod tls;
pub mod transcribe;
pub mod worker;
