pub mod docker;
pub mod native;
pub mod traits;
pub mod wasm;

#[cfg(feature = "runtime-boxlite")]
pub mod boxlite;

pub use docker::DockerRuntime;
pub use native::NativeRuntime;
pub use traits::RuntimeAdapter;
pub use wasm::{WasmCapabilities, WasmRuntime};

#[cfg(feature = "runtime-boxlite")]
pub use boxlite::BoxliteRuntimeAdapter;

use crate::config::RuntimeConfig;

#[cfg(feature = "runtime-boxlite")]
use anyhow::Context;

/// Factory: create the right runtime from config
pub fn create_runtime(config: &RuntimeConfig) -> anyhow::Result<Box<dyn RuntimeAdapter>> {
    match config.kind.as_str() {
        "native" => Ok(Box::new(NativeRuntime::new())),
        "docker" => Ok(Box::new(DockerRuntime::new(config.docker.clone()))),
        "wasm" => Ok(Box::new(WasmRuntime::new(config.wasm.clone()))),
        "boxlite" => {
            #[cfg(feature = "runtime-boxlite")]
            {
                let workspace_dir = std::env::current_dir()
                    .context("Failed to determine current directory")?;
                let runtime = BoxliteRuntimeAdapter::new(config.boxlite.clone(), workspace_dir);
                runtime.validate_config()?;
                Ok(Box::new(runtime))
            }
            #[cfg(not(feature = "runtime-boxlite"))]
            {
                anyhow::bail!(
                    "runtime.kind='boxlite' requires the 'runtime-boxlite' feature. \
                     Rebuild with: cargo build --features runtime-boxlite"
                )
            }
        }
        "cloudflare" => anyhow::bail!(
            "runtime.kind='cloudflare' is not implemented yet. Use runtime.kind='native' for now."
        ),
        other if other.trim().is_empty() => {
            anyhow::bail!("runtime.kind cannot be empty. Supported values: native, docker, wasm, boxlite")
        }
        other => {
            anyhow::bail!("Unknown runtime kind '{other}'. Supported values: native, docker, wasm, boxlite")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_native() {
        let cfg = RuntimeConfig {
            kind: "native".into(),
            ..RuntimeConfig::default()
        };
        let rt = create_runtime(&cfg).unwrap();
        assert_eq!(rt.name(), "native");
        assert!(rt.has_shell_access());
    }

    #[test]
    fn factory_docker() {
        let cfg = RuntimeConfig {
            kind: "docker".into(),
            ..RuntimeConfig::default()
        };
        let rt = create_runtime(&cfg).unwrap();
        assert_eq!(rt.name(), "docker");
        assert!(rt.has_shell_access());
    }

    #[test]
    fn factory_wasm() {
        let cfg = RuntimeConfig {
            kind: "wasm".into(),
            ..RuntimeConfig::default()
        };
        let rt = create_runtime(&cfg).unwrap();
        assert_eq!(rt.name(), "wasm");
        assert!(!rt.has_shell_access());
    }

    #[test]
    fn factory_cloudflare_errors() {
        let cfg = RuntimeConfig {
            kind: "cloudflare".into(),
            ..RuntimeConfig::default()
        };
        match create_runtime(&cfg) {
            Err(err) => assert!(err.to_string().contains("not implemented")),
            Ok(_) => panic!("cloudflare runtime should error"),
        }
    }

    #[test]
    fn factory_unknown_errors() {
        let cfg = RuntimeConfig {
            kind: "wasm-edge-unknown".into(),
            ..RuntimeConfig::default()
        };
        match create_runtime(&cfg) {
            Err(err) => assert!(err.to_string().contains("Unknown runtime kind")),
            Ok(_) => panic!("unknown runtime should error"),
        }
    }

    #[test]
    fn factory_empty_errors() {
        let cfg = RuntimeConfig {
            kind: String::new(),
            ..RuntimeConfig::default()
        };
        match create_runtime(&cfg) {
            Err(err) => assert!(err.to_string().contains("cannot be empty")),
            Ok(_) => panic!("empty runtime should error"),
        }
    }

    #[test]
    fn factory_boxlite_without_feature_errors() {
        let cfg = RuntimeConfig {
            kind: "boxlite".into(),
            ..RuntimeConfig::default()
        };
        match create_runtime(&cfg) {
            Err(err) => {
                #[cfg(not(feature = "runtime-boxlite"))]
                assert!(
                    err.to_string().contains("runtime-boxlite"),
                    "expected feature requirement error, got: {err}"
                );
                #[cfg(feature = "runtime-boxlite")]
                {
                    // With feature enabled, may succeed or fail depending on platform
                    let _ = err;
                }
            }
            Ok(rt) => {
                #[cfg(feature = "runtime-boxlite")]
                {
                    assert_eq!(rt.name(), "boxlite");
                }
                #[cfg(not(feature = "runtime-boxlite"))]
                {
                    let _ = rt;
                    panic!("boxlite should error without feature flag");
                }
            }
        }
    }
}
