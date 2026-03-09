//! BoxLite runtime — micro-VM sandbox for AI agents.
//!
//! Provides hardware-level isolation via embedded micro-VMs.
//! Each Box runs in its own VM with:
//! - **Hardware isolation**: KVM (Linux) / Hypervisor.framework (macOS)
//! - **OS-level sandboxing**: seccomp (Linux) / sandbox-exec (macOS)
//! - **OCI containers**: Standard Docker images
//! - **No daemon required**: Embedded library, no background service
//!
//! # Feature Gate
//!
//! This module requires the `runtime-boxlite` feature to be enabled:
//!
//! ```bash
//! cargo build --features runtime-boxlite
//! ```
//!
//! # Platform Support
//!
//! - **macOS**: Apple Silicon (M1/M2/M3) only
//! - **Linux**: KVM support required (`/dev/kvm` accessible)
//!
//! # Configuration
//!
//! ```toml
//! [runtime]
//! kind = "boxlite"
//!
//! [runtime.boxlite]
//! image = "alpine:3.20"
//! cpus = 1
//! memory_mb = 256
//! network_mode = "disabled"
//! ```

use super::traits::RuntimeAdapter;
use crate::config::{BoxliteNetworkMode, BoxliteRuntimeConfig};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[cfg(feature = "runtime-boxlite")]
use boxlite::{BoxliteRuntime, BoxOptions, BoxCommand, RootfsSpec};
#[cfg(feature = "runtime-boxlite")]
use boxlite::runtime::options::NetworkSpec;

/// BoxLite runtime — executes commands in micro-VM sandboxes.
///
/// This implementation provides hardware-level isolation by running each
/// command in its own lightweight virtual machine with a separate kernel.
pub struct BoxliteRuntimeAdapter {
    config: BoxliteRuntimeConfig,
    workspace_dir: PathBuf,

    /// Semaphore to limit concurrent Boxes.
    box_semaphore: Arc<Semaphore>,

    /// BoxLite runtime (feature-gated).
    #[cfg(feature = "runtime-boxlite")]
    runtime: &'static BoxliteRuntime,
}

impl BoxliteRuntimeAdapter {
    /// Create a new BoxLite runtime adapter.
    ///
    /// # Arguments
    ///
    /// * `config` - BoxLite runtime configuration
    /// * `workspace_dir` - Directory to mount as workspace in Boxes
    pub fn new(config: BoxliteRuntimeConfig, workspace_dir: PathBuf) -> Self {
        let max_boxes = config.max_boxes as usize;
        Self {
            config,
            workspace_dir,
            box_semaphore: Arc::new(Semaphore::new(max_boxes)),
            #[cfg(feature = "runtime-boxlite")]
            runtime: BoxliteRuntime::default_runtime(),
        }
    }

    /// Check if BoxLite is available on this platform.
    ///
    /// Returns `true` if:
    /// - The `runtime-boxlite` feature is enabled
    /// - Running on a supported platform (macOS ARM64 or Linux with KVM)
    pub fn is_available() -> bool {
        #[cfg(feature = "runtime-boxlite")]
        {
            // Check platform support
            #[cfg(target_os = "macos")]
            {
                // macOS requires Apple Silicon
                #[cfg(target_arch = "aarch64")]
                return true;
                #[cfg(not(target_arch = "aarch64"))]
                return false;
            }
            #[cfg(target_os = "linux")]
            {
                // Linux requires KVM
                Path::new("/dev/kvm").exists()
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            {
                false
            }
        }
        #[cfg(not(feature = "runtime-boxlite"))]
        {
            false
        }
    }

    /// Validate the configuration and platform availability.
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - The `runtime-boxlite` feature is not enabled
    /// - The platform is not supported
    /// - Configuration values are invalid
    pub fn validate_config(&self) -> Result<()> {
        #[cfg(not(feature = "runtime-boxlite"))]
        {
            bail!(
                "BoxLite runtime requires the 'runtime-boxlite' feature. \
                 Rebuild with: cargo build --features runtime-boxlite"
            );
        }

        #[cfg(feature = "runtime-boxlite")]
        {
            if !Self::is_available() {
                #[cfg(target_os = "macos")]
                bail!(
                    "BoxLite requires Apple Silicon (ARM64) on macOS. \
                     Intel Macs are not supported."
                );
                #[cfg(target_os = "linux")]
                bail!(
                    "BoxLite requires KVM support on Linux. \
                     Ensure /dev/kvm exists and is accessible."
                );
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                bail!("BoxLite is only supported on macOS (ARM64) and Linux (with KVM).");
            }

            if self.config.cpus == 0 {
                bail!("runtime.boxlite.cpus must be at least 1");
            }

            if self.config.memory_mb < 64 {
                bail!("runtime.boxlite.memory_mb must be at least 64");
            }

            Ok(())
        }
    }

    /// Build a human-readable description of Box options for logging.
    fn describe_box_options(&self) -> String {
        format!(
            "image={}, cpus={}, memory_mb={}MB, network={:?}, mount_workspace={}",
            self.config.image,
            self.config.cpus,
            self.config.memory_mb,
            self.config.network_mode,
            self.config.mount_workspace
        )
    }
}

impl RuntimeAdapter for BoxliteRuntimeAdapter {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn name(&self) -> &str {
        "boxlite"
    }

    fn has_shell_access(&self) -> bool {
        Self::is_available()
    }

    fn has_filesystem_access(&self) -> bool {
        self.config.mount_workspace
    }

    fn storage_path(&self) -> PathBuf {
        if self.config.mount_workspace {
            self.workspace_dir.join(".zeroclaw")
        } else {
            std::env::temp_dir().join(".zeroclaw-boxlite")
        }
    }

    fn supports_long_running(&self) -> bool {
        // BoxLite supports persistent Boxes with idle timeout
        true
    }

    fn memory_budget(&self) -> u64 {
        (self.config.memory_mb as u64) * 1024 * 1024
    }

    fn build_shell_command(
        &self,
        _command: &str,
        _workspace_dir: &Path,
    ) -> anyhow::Result<tokio::process::Command> {
        // BoxLite doesn't use tokio::process::Command directly.
        // Instead, it uses the BoxLite SDK's exec API (async).
        // This method returns an error; the caller should use the
        // feature-gated async execution path instead.
        bail!(
            "BoxLite runtime does not support build_shell_command(). \
             BoxLite uses async execution via the boxlite SDK. \
             Enable 'runtime-boxlite' feature and use the async execution path."
        )
    }
}

// ── Feature-gated implementation ──

#[cfg(feature = "runtime-boxlite")]
impl BoxliteRuntimeAdapter {
    /// Build BoxOptions from the runtime configuration.
    fn build_box_options(&self) -> BoxOptions {
        let mut options = BoxOptions {
            rootfs: RootfsSpec::Image(self.config.image.clone()),
            ..BoxOptions::default()
        };

        // Set CPU limit
        if self.config.cpus > 0 {
            options.cpus = Some(self.config.cpus as u8);
        }

        // Set memory limit (convert MB to MiB)
        if self.config.memory_mb > 0 {
            options.memory_mib = Some(self.config.memory_mb as u32);
        }

        // Set network mode (BoxLite only supports Isolated for now)
        options.network = match self.config.network_mode {
            BoxliteNetworkMode::Disabled | BoxliteNetworkMode::Outbound | BoxliteNetworkMode::Full => {
                NetworkSpec::Isolated
            }
        };

        // Add workspace volume if enabled
        if self.config.mount_workspace {
            // TODO: Add volume mounting once boxlite crate supports it
            // For now, we rely on the default behavior
        }

        options
    }

    /// Execute a command in a Box and return the output.
    ///
    /// This is the primary execution method for BoxLite, using the
    /// embedded boxlite SDK for async micro-VM management.
    ///
    /// # Arguments
    ///
    /// * `command` - Shell command to execute in the Box
    ///
    /// # Returns
    ///
    /// Returns the stdout output on success, or an error if execution fails.
    pub async fn exec_in_box(&mut self, command: &str) -> Result<String> {
        use futures_util::StreamExt;

        // Acquire semaphore permit (limits concurrent Boxes)
        let _permit = self
            .box_semaphore
            .clone()
            .acquire_owned()
            .await
            .context("Failed to acquire Box semaphore")?;

        // Build box options from config
        let options = self.build_box_options();

        // Generate a unique box name
        let box_name = format!("zeroclaw-box-{}", uuid::Uuid::new_v4());

        // Create the box
        let box_handle = self.runtime
            .create(options, Some(box_name))
            .await
            .context("Failed to create Box")?;

        // Execute the command via sh -c
        let mut execution = box_handle
            .exec(BoxCommand::new("sh").arg("-c").arg(command))
            .await
            .context("Failed to start command in Box")?;

        // Collect stdout from stream
        let mut stdout_lines = Vec::new();
        if let Some(mut stdout) = execution.stdout() {
            while let Some(line) = stdout.next().await {
                stdout_lines.push(line);
            }
        }

        // Wait for completion
        let result = execution
            .wait()
            .await
            .context("Failed to wait for command completion")?;

        // Check exit status
        if result.exit_code != 0 {
            let error_msg = result.error_message.as_deref().unwrap_or("unknown error");
            bail!(
                "Command failed with exit code {}: {}",
                result.exit_code,
                error_msg
            );
        }

        Ok(stdout_lines.join("\n"))
    }
}

// ── Clone implementation ──

impl Clone for BoxliteRuntimeAdapter {
    fn clone(&self) -> Self {
        Self {
            config: self.config.clone(),
            workspace_dir: self.workspace_dir.clone(),
            box_semaphore: self.box_semaphore.clone(),
            #[cfg(feature = "runtime-boxlite")]
            runtime: self.runtime,
        }
    }
}

// ── Unit Tests ──

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> BoxliteRuntimeConfig {
        BoxliteRuntimeConfig {
            image: "alpine:3.20".into(),
            cpus: 1,
            memory_mb: 256,
            mount_workspace: true,
            readonly_workspace: false,
            network_mode: BoxliteNetworkMode::Disabled,
            max_boxes: 10,
            idle_timeout_secs: 300,
            verbose: false,
            volumes: Vec::new(),
        }
    }

    #[test]
    fn boxlite_default_config_is_secure() {
        let config = BoxliteRuntimeConfig::default();
        assert!(config.mount_workspace, "mount_workspace should default to true");
        assert!(
            !config.readonly_workspace,
            "readonly_workspace should default to false"
        );
        assert_eq!(
            config.network_mode,
            BoxliteNetworkMode::Disabled,
            "network_mode should default to Disabled"
        );
        assert_eq!(config.max_boxes, 10, "max_boxes should default to 10");
        assert_eq!(
            config.idle_timeout_secs, 300,
            "idle_timeout_secs should default to 300"
        );
    }

    #[test]
    fn boxlite_name() {
        let config = test_config();
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        assert_eq!(runtime.name(), "boxlite");
    }

    #[test]
    fn boxlite_memory_budget() {
        let config = BoxliteRuntimeConfig {
            memory_mb: 512,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        assert_eq!(runtime.memory_budget(), 512 * 1024 * 1024);
    }

    #[test]
    fn boxlite_storage_path_with_workspace() {
        let config = BoxliteRuntimeConfig {
            mount_workspace: true,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/workspace"));
        assert_eq!(
            runtime.storage_path(),
            PathBuf::from("/workspace/.zeroclaw")
        );
    }

    #[test]
    fn boxlite_storage_path_without_workspace() {
        let config = BoxliteRuntimeConfig {
            mount_workspace: false,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/workspace"));
        assert!(runtime.storage_path().ends_with(".zeroclaw-boxlite"));
    }

    #[test]
    fn boxlite_has_filesystem_access() {
        let config_with_mount = BoxliteRuntimeConfig {
            mount_workspace: true,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config_with_mount, PathBuf::from("/tmp"));
        assert!(runtime.has_filesystem_access());

        let config_without_mount = BoxliteRuntimeConfig {
            mount_workspace: false,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config_without_mount, PathBuf::from("/tmp"));
        assert!(!runtime.has_filesystem_access());
    }

    #[test]
    fn boxlite_supports_long_running() {
        let config = test_config();
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        assert!(runtime.supports_long_running());
    }

    #[test]
    fn boxlite_describe_box_options() {
        let config = BoxliteRuntimeConfig {
            image: "python:3.12-slim".into(),
            cpus: 2,
            memory_mb: 512,
            network_mode: BoxliteNetworkMode::Outbound,
            mount_workspace: true,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/workspace"));
        let desc = runtime.describe_box_options();
        assert!(desc.contains("python:3.12-slim"));
        assert!(desc.contains("cpus=2"));
        assert!(desc.contains("memory_mb=512MB"));
        assert!(desc.contains("network=Outbound"));
    }

    #[test]
    fn boxlite_build_shell_command_errors() {
        let config = test_config();
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        let result = runtime.build_shell_command("echo test", Path::new("/tmp"));
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("BoxLite"));
    }

    #[test]
    fn boxlite_validate_config_requires_feature() {
        let config = test_config();
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        let result = runtime.validate_config();

        #[cfg(not(feature = "runtime-boxlite"))]
        {
            assert!(result.is_err());
            assert!(result.unwrap_err().to_string().contains("runtime-boxlite"));
        }

        // With feature enabled, validation depends on platform availability
        #[cfg(feature = "runtime-boxlite")]
        {
            // On supported platforms, valid config should pass
            // On unsupported platforms, it should error
            if BoxliteRuntimeAdapter::is_available() {
                assert!(result.is_ok());
            } else {
                assert!(result.is_err());
            }
        }
    }

    #[test]
    fn boxlite_validate_config_rejects_zero_cpus() {
        let config = BoxliteRuntimeConfig {
            cpus: 0,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        let result = runtime.validate_config();

        #[cfg(feature = "runtime-boxlite")]
        {
            if BoxliteRuntimeAdapter::is_available() {
                assert!(result.is_err());
                assert!(result.unwrap_err().to_string().contains("cpus"));
            }
        }
    }

    #[test]
    fn boxlite_validate_config_rejects_low_memory() {
        let config = BoxliteRuntimeConfig {
            memory_mb: 32,
            ..test_config()
        };
        let runtime = BoxliteRuntimeAdapter::new(config, PathBuf::from("/tmp"));
        let result = runtime.validate_config();

        #[cfg(feature = "runtime-boxlite")]
        {
            if BoxliteRuntimeAdapter::is_available() {
                assert!(result.is_err());
                assert!(result.unwrap_err().to_string().contains("memory_mb"));
            }
        }
    }

    #[test]
    fn boxlite_clone_preserves_config() {
        let config = test_config();
        let runtime = BoxliteRuntimeAdapter::new(config.clone(), PathBuf::from("/workspace"));
        let cloned = runtime.clone();

        assert_eq!(runtime.name(), cloned.name());
        assert_eq!(runtime.memory_budget(), cloned.memory_budget());
        assert_eq!(runtime.storage_path(), cloned.storage_path());
    }
}
