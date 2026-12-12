//! Running a build in isolation. The worker detects what the host allows
//! and uses the strongest tier available:
//!
//! - **Namespaces** (`bubblewrap`): new user, mount, PID, network, IPC and
//!   UTS namespaces. The sandbox sees only the system directories TeX needs
//!   (read-only) and the project (read-write); no network; a throwaway UID;
//!   rlimits on CPU, memory, file size and processes.
//! - **Plain**: when the worker runs as root, each build gets a UID no
//!   other running build has, and a project directory belongs to its build
//!   only while it runs (root-only, mode 0700, otherwise); rlimits and a
//!   cleared environment. For hosts that forbid namespaces. System files
//!   readable by everyone stay readable: the compiler image hardens them.
//!
//! - **gVisor** (`runsc`, strongest): each command runs in its own gVisor
//!   sandbox, so the build talks to a user-space kernel instead of the
//!   host's. The root filesystem is an empty read-only directory with the
//!   same read-only system mounts as the namespace tier, the project
//!   bind-mounted read-write, a private `/tmp`, no network (`--network=none`)
//!   and the same rlimits. It needs the worker to run as root; the project
//!   belongs to the sandbox UID only while its build runs.
//!
//! See `docs/security.md`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use texink_contracts::worker::SandboxTier;
use tokio::process::Command;

/// UID and GID compiles run as inside the namespace tier.
pub const SANDBOX_ID: u32 = 65534;
/// First UID of the plain tier's per-build range. Nothing on a normal
/// system uses UIDs this high.
const PLAIN_UID_BASE: u32 = 1_600_000_000;

/// The identity one build runs under. Returned by [`Sandbox::prepare`] and
/// given back with [`Sandbox::release`].
#[derive(Debug)]
pub struct Lease {
    uid: u32,
    project: PathBuf,
    in_use: Option<Arc<Mutex<BTreeSet<u32>>>>,
    /// gVisor tier: the project was handed to the sandbox UID.
    chowned: bool,
    /// gVisor tier: containers started for this build, with their bundles,
    /// removed on release.
    containers: Mutex<Vec<(String, PathBuf)>>,
}

impl Lease {
    fn new(uid: u32, project: &Path) -> Self {
        Self {
            uid,
            project: project.to_path_buf(),
            in_use: None,
            chowned: false,
            containers: Mutex::default(),
        }
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(in_use) = &self.in_use {
            in_use
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&self.uid);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Preference {
    /// The strongest tier that works here.
    Auto,
    Gvisor,
    Namespaces,
    Plain,
}

#[derive(Debug, Clone)]
pub struct Limits {
    /// CPU seconds.
    pub cpu_secs: u64,
    /// Address space, bytes.
    pub memory_bytes: u64,
    /// Largest file a build may write, bytes.
    pub file_bytes: u64,
    /// Processes the sandbox UID may run.
    pub processes: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            cpu_secs: 900,
            memory_bytes: 4 << 30,
            file_bytes: 512 << 20,
            processes: 256,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Sandbox {
    tier: SandboxTier,
    bwrap: Option<PathBuf>,
    /// gVisor tier: the `runsc` binary and its state directory.
    runsc: Option<(PathBuf, PathBuf)>,
    limits: Limits,
    /// PATH inside the sandbox.
    path: String,
    /// Plain-tier UIDs of running builds.
    in_use: Arc<Mutex<BTreeSet<u32>>>,
}

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("namespaces were requested but bubblewrap does not work here: {0}")]
    NamespacesUnavailable(String),
    #[error("gVisor was requested but runsc does not work here: {0}")]
    GvisorUnavailable(String),
}

/// Makes container ids unique within this worker.
static CONTAINER_SEQ: AtomicU64 = AtomicU64::new(0);

/// System directories mounted read-only in the namespace tier when they
/// exist. Nothing else of the host is visible.
const READ_ONLY: &[&str] = &[
    "/usr",
    "/etc/texmf",
    "/etc/fonts",
    "/etc/alternatives",
    "/etc/ld.so.cache",
    "/var/lib/texmf",
    "/opt/texlive",
];

/// Top-level directories that are symlinks into `/usr` on merged-usr
/// systems and real directories elsewhere.
const ROOT_LINKS: &[&str] = &["/bin", "/sbin", "/lib", "/lib32", "/lib64"];

impl Sandbox {
    pub async fn detect(preference: Preference, limits: Limits) -> Result<Self, SandboxError> {
        let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
        let plain = Self {
            tier: SandboxTier::Plain,
            bwrap: None,
            runsc: None,
            limits: limits.clone(),
            path: path.clone(),
            in_use: Arc::default(),
        };
        if preference == Preference::Plain {
            return Ok(plain);
        }
        if matches!(preference, Preference::Auto | Preference::Gvisor) {
            match Self::gvisor(&plain).await {
                Ok(sandbox) => return Ok(sandbox),
                Err(reason) if preference == Preference::Gvisor => {
                    return Err(SandboxError::GvisorUnavailable(reason));
                }
                Err(reason) => tracing::info!(%reason, "gVisor is not available here"),
            }
        }
        match find_in_path("bwrap") {
            Some(bwrap) => {
                let candidate = Self {
                    tier: SandboxTier::Namespaces,
                    bwrap: Some(bwrap),
                    ..plain.clone()
                };
                match candidate.probe().await {
                    Ok(()) => Ok(candidate),
                    Err(reason) if preference == Preference::Namespaces => {
                        Err(SandboxError::NamespacesUnavailable(reason))
                    }
                    Err(reason) => {
                        tracing::warn!(%reason, "bubblewrap does not work here; using the plain tier");
                        Ok(plain)
                    }
                }
            }
            None if preference == Preference::Namespaces => Err(
                SandboxError::NamespacesUnavailable("bwrap is not installed".into()),
            ),
            None => Ok(plain),
        }
    }

    /// The gVisor tier, if `runsc` is installed, the worker is root and a
    /// test sandbox runs.
    async fn gvisor(base: &Self) -> Result<Self, String> {
        let runsc = find_in_path("runsc").ok_or("runsc is not installed")?;
        if !running_as_root() {
            return Err("the gVisor tier needs the worker to run as root".into());
        }
        let state = std::env::temp_dir().join(format!("texink-runsc-{}", std::process::id()));
        std::fs::create_dir_all(state.join("bundles")).map_err(|e| e.to_string())?;
        let candidate = Self {
            tier: SandboxTier::Gvisor,
            runsc: Some((runsc, state)),
            ..base.clone()
        };
        candidate.probe().await?;
        Ok(candidate)
    }

    pub fn tier(&self) -> SandboxTier {
        self.tier
    }

    /// Runs `true` in a sandbox to check the host allows it.
    async fn probe(&self) -> Result<(), String> {
        // Unique per probe: probes running at once (tests, several workers in one
        // process) must not remove each other's directory.
        static PROBES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("texink-probe-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let lease = Lease::new(SANDBOX_ID, &dir);
        let output = match self.command(&lease, &dir, "true", &[], &[]) {
            Ok(mut command) => command.stdin(Stdio::null()).output().await,
            Err(error) => Err(error),
        };
        self.remove_containers(&lease);
        let _ = std::fs::remove_dir_all(&dir);
        match output {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// A command that runs `program` in the sandbox with `project` as its
    /// only writable directory and `workdir` (inside `project`) as its
    /// working directory. The command leads its own process group so the
    /// whole build can be killed.
    pub fn command(
        &self,
        lease: &Lease,
        workdir: &Path,
        program: &str,
        args: &[String],
        env: &[(&str, String)],
    ) -> std::io::Result<Command> {
        let project = lease.project.as_path();
        let limited = self.limited(program, args);
        let mut command = match (&self.tier, &self.bwrap) {
            (SandboxTier::Gvisor, _) => self.gvisor_command(lease, workdir, limited, env)?,
            (SandboxTier::Namespaces, Some(bwrap)) => {
                let inside = Path::new("/project")
                    .join(workdir.strip_prefix(project).unwrap_or(Path::new("")));
                let mut command = Command::new(bwrap);
                command.args([
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--cap-drop",
                    "ALL",
                    "--uid",
                    "65534",
                    "--gid",
                    "65534",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--tmpfs",
                    "/tmp",
                ]);
                for dir in READ_ONLY {
                    if Path::new(dir).exists() {
                        command.args(["--ro-bind", dir, dir]);
                    }
                }
                for link in ROOT_LINKS {
                    let path = Path::new(link);
                    match std::fs::read_link(path) {
                        Ok(target) => {
                            command.arg("--symlink").arg(target).arg(link);
                        }
                        Err(_) if path.is_dir() => {
                            command.args(["--ro-bind", link, link]);
                        }
                        Err(_) => {}
                    }
                }
                command
                    .arg("--bind")
                    .arg(project)
                    .arg("/project")
                    .arg("--chdir")
                    .arg(inside)
                    .args(["--clearenv", "--setenv", "PATH", &self.path])
                    .args(["--setenv", "HOME", "/tmp"]);
                for (key, value) in env {
                    command.args(["--setenv", key, value]);
                }
                command.arg("--").args(limited);
                command
            }
            _ => {
                // No private /tmp here: temporary paths go inside the
                // project so builds never share them.
                let private_tmp = project.join(".tmp");
                let _ = std::fs::create_dir_all(&private_tmp);
                let mut command = Command::new(&limited[0]);
                command
                    .args(&limited[1..])
                    .current_dir(workdir)
                    .env_clear()
                    .env("PATH", &self.path)
                    .env("HOME", &private_tmp)
                    .env("TMPDIR", &private_tmp);
                for (key, value) in env {
                    match value.strip_prefix("/tmp/") {
                        Some(rest) => command.env(key, private_tmp.join(rest)),
                        None => command.env(key, value),
                    };
                }
                if running_as_root() {
                    command.uid(lease.uid).gid(lease.uid);
                }
                command
            }
        };
        command
            .process_group(0)
            .kill_on_drop(true)
            .stdin(Stdio::null());
        Ok(command)
    }

    /// Writes an OCI bundle for one command and returns `runsc run` for it.
    fn gvisor_command(
        &self,
        lease: &Lease,
        workdir: &Path,
        args: Vec<String>,
        env: &[(&str, String)],
    ) -> std::io::Result<Command> {
        let Some((runsc, state)) = &self.runsc else {
            return Err(std::io::Error::other("the gVisor tier has no runsc"));
        };
        let project = lease.project.as_path();
        let id = format!(
            "texink-{}-{}",
            std::process::id(),
            CONTAINER_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let bundle = state.join("bundles").join(&id);
        let rootfs = bundle.join("rootfs");
        std::fs::create_dir_all(&rootfs)?;
        lease
            .containers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push((id.clone(), bundle.clone()));

        // An empty root with only what TeX needs, like the namespace tier.
        for link in ROOT_LINKS {
            if let Ok(target) = std::fs::read_link(link) {
                std::os::unix::fs::symlink(target, rootfs.join(&link[1..]))?;
            }
        }
        let mut mounts = vec![
            serde_json::json!({"destination": "/proc", "type": "proc", "source": "proc"}),
            serde_json::json!({"destination": "/dev", "type": "tmpfs", "source": "tmpfs"}),
            serde_json::json!({"destination": "/tmp", "type": "tmpfs", "source": "tmpfs"}),
        ];
        let read_only = READ_ONLY.iter().copied().chain(
            ROOT_LINKS
                .iter()
                .copied()
                .filter(|l| std::fs::read_link(l).is_err() && Path::new(l).is_dir()),
        );
        for dir in read_only {
            if Path::new(dir).exists() {
                mounts.push(serde_json::json!({
                    "destination": dir, "type": "bind", "source": dir,
                    "options": ["rbind", "ro", "nosuid", "nodev"],
                }));
            }
        }
        mounts.push(serde_json::json!({
            "destination": "/project", "type": "bind", "source": project,
            "options": ["rbind", "rw", "nosuid", "nodev"],
        }));
        let cwd =
            Path::new("/project").join(workdir.strip_prefix(project).unwrap_or(Path::new("")));
        let mut environment = vec![format!("PATH={}", self.path), "HOME=/tmp".to_owned()];
        environment.extend(env.iter().map(|(k, v)| format!("{k}={v}")));
        let config = serde_json::json!({
            "ociVersion": "1.0.2",
            "process": {
                "user": {"uid": SANDBOX_ID, "gid": SANDBOX_ID},
                "args": args,
                "env": environment,
                "cwd": cwd,
                "noNewPrivileges": true,
                "capabilities": {},
            },
            "root": {"path": "rootfs", "readonly": true},
            "hostname": "texink",
            "mounts": mounts,
            "linux": {"namespaces": [
                {"type": "pid"}, {"type": "network"}, {"type": "ipc"},
                {"type": "uts"}, {"type": "mount"},
            ]},
        });
        std::fs::write(bundle.join("config.json"), config.to_string())?;

        let mut command = Command::new(runsc);
        command
            .arg("--root")
            .arg(state.join("state"))
            .args([
                "--network=none",
                "--ignore-cgroups",
                "--platform=systrap",
                "run",
                "--bundle",
            ])
            .arg(&bundle)
            .arg(&id)
            .env_clear()
            .env("PATH", &self.path);
        Ok(command)
    }

    /// Stops and forgets the gVisor containers of a build.
    fn remove_containers(&self, lease: &Lease) {
        let Some((runsc, state)) = &self.runsc else {
            return;
        };
        let containers =
            std::mem::take(&mut *lease.containers.lock().unwrap_or_else(|p| p.into_inner()));
        for (id, bundle) in containers {
            // `run` removes a container that exits; a killed one stays.
            let _ = std::process::Command::new(runsc)
                .arg("--root")
                .arg(state.join("state"))
                .args(["delete", "--force", &id])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = std::fs::remove_dir_all(&bundle);
        }
    }

    /// `prlimit --cpu=… --as=… --fsize=… --core=0 [--nproc=…] -- program args…`
    fn limited(&self, program: &str, args: &[String]) -> Vec<String> {
        let limits = &self.limits;
        let mut out = vec![
            "prlimit".to_owned(),
            format!("--cpu={}", limits.cpu_secs),
            format!("--as={}", limits.memory_bytes),
            format!("--fsize={}", limits.file_bytes),
            "--core=0".to_owned(),
        ];
        // A process limit only makes sense for a UID nothing else uses.
        if self.tier == SandboxTier::Namespaces || running_as_root() {
            out.push(format!("--nproc={}", limits.processes));
        }
        out.push("--".to_owned());
        out.push(program.to_owned());
        out.extend(args.iter().cloned());
        out
    }

    /// Hands a project directory to a new build. In the plain tier as
    /// root, the build gets a UID of its own, the project is given to it,
    /// and the directories above may be crossed but not listed.
    pub fn prepare(&self, cache_dir: &Path, project: &Path) -> std::io::Result<Lease> {
        let mut lease = Lease::new(SANDBOX_ID, project);
        if self.tier == SandboxTier::Gvisor {
            // The sandbox UID writes the project; other builds never see it
            // because each sandbox mounts only its own project.
            chown_tree(project, SANDBOX_ID)?;
            lease.chowned = true;
            return Ok(lease);
        }
        if self.tier == SandboxTier::Plain && running_as_root() {
            use std::os::unix::fs::PermissionsExt;
            let mut dir = project.parent();
            while let Some(current) = dir {
                std::fs::set_permissions(current, std::fs::Permissions::from_mode(0o711))?;
                if current == cache_dir {
                    break;
                }
                dir = current.parent();
            }
            {
                let mut in_use = self.in_use.lock().unwrap_or_else(|p| p.into_inner());
                let uid = (PLAIN_UID_BASE..)
                    .find(|uid| !in_use.contains(uid))
                    .unwrap_or(PLAIN_UID_BASE);
                in_use.insert(uid);
                lease.uid = uid;
            }
            lease.in_use = Some(self.in_use.clone());
            chown_tree(project, lease.uid)?;
            // The project root may be listed by its own build only.
            std::fs::set_permissions(project, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(lease)
    }

    /// Ends a build: in the plain tier the project goes back to root so no
    /// later build of another project can reach it.
    pub fn release(&self, lease: Lease) -> std::io::Result<()> {
        self.remove_containers(&lease);
        if lease.in_use.is_some() || lease.chowned {
            chown_tree(&lease.project, 0)?;
        }
        Ok(())
    }
}

fn running_as_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    // The worker's own process directory is owned by its UID.
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

fn chown_tree(path: &Path, id: u32) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    std::os::unix::fs::chown(path, Some(id), Some(id))?;
    if meta.is_dir() {
        for entry in std::fs::read_dir(path)? {
            chown_tree(&entry?.path(), id)?;
        }
    }
    Ok(())
}

fn find_in_path(program: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(program))
            .find(|candidate| candidate.is_file())
    })
}
