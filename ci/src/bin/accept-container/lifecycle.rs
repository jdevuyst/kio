//! Run lifecycle actions in order. The Node driver checks the editor API,
//! validates image provenance and records the result of each phase.
use super::{Host, Result, path, read, run};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::Duration,
};

pub const PHASES: [&str; 19] = [
    "pull",
    "registry",
    "cli",
    "ownership",
    "checkout",
    "create",
    "tools",
    "server",
    "first-attach",
    "first-editor",
    "restart",
    "reconnect",
    "reconnect-attach",
    "reconnect-editor",
    "refresh",
    "refresh-tools",
    "refreshed-attach",
    "refreshed-editor",
    "injection",
];
const DRIVER: &str = "/acceptance/driver.cjs";

pub struct Session<'a> {
    host: &'a Host,
    out: &'a str,
    name: String,
    control: String,
    checkout: String,
}

impl<'a> Session<'a> {
    pub fn new(host: &'a Host, out: &'a str) -> Result<Self> {
        let control = format!("{out}/control");
        fs::create_dir(&control)?;
        fs::create_dir(format!("{control}/tmp"))?;
        fs::copy(
            host.repo
                .join("ci/infra/devcontainer-acceptance/driver.cjs"),
            format!("{control}/driver.cjs"),
        )?;
        let mut nonce = [0u8; 16];
        File::open("/dev/urandom")?.read_exact(&mut nonce)?;
        Ok(Self {
            host,
            out,
            control,
            checkout: format!("{out}/checkout"),
            name: format!("kio-acceptance-{:032x}", u128::from_be_bytes(nonce)),
        })
    }

    fn phase(&self, name: &str, args: &[&str]) -> Result<()> {
        eprintln!("devcontainer-acceptance: {name}");
        let mut cmd = self.host.driver("execute");
        cmd.args([self.out, name]).args(args);
        // The driver has shorter, phase-specific timeouts. Supervise the
        // foreground driver too so cancellation reaches its detached children.
        let code = kio_ci_scheduler::run_with_timeout(cmd, Duration::from_secs(95 * 60))?;
        if code != 0 {
            return Err(format!("{name} failed ({code}), see {}/{name}.log", self.out).into());
        }
        Ok(())
    }
    fn inspect(&self, args: &[&str], file: &str) -> Result<()> {
        run(self
            .host
            .command("docker")
            .args(args)
            .stdout(File::create(format!("{}/{file}", self.out))?))
    }
    pub fn exercise(
        &self,
        image: &str,
        refresh: &str,
        server: &str,
        editor: &str,
        cpus: &str,
        memory: &str,
    ) -> Result<()> {
        let host = self.host;
        let out = self.out;
        let repo = path(&host.repo)?;
        let name = &self.name;
        let control = &self.control;
        let checkout = &self.checkout;
        self.phase("pull", &["docker", "pull", image])?;
        self.phase(
            "registry",
            &["docker", "buildx", "imagetools", "inspect", image, "--raw"],
        )?;
        self.phase("cli", &["devcontainer", "--version"])?;
        self.phase(
            "ownership",
            &[
                "docker",
                "run",
                "--rm",
                "--name",
                &format!("{name}-uid"),
                "--label",
                &format!("kio.acceptance={name}-uid"),
                "--user",
                "vscode",
                "--entrypoint",
                "id",
                image,
                "-u",
            ],
        )?;
        run(host.driver("ownership").arg(format!("{out}/ownership.log")))?;
        self.inspect(&["image", "inspect", image], "control/image.json")?;
        self.inspect(&["info", "--format", "{{json .}}"], "docker-host.json")?;
        let info = format!("{control}/image.json");
        let provenance = format!("{control}/provenance.json");
        let base = read(host.driver("image-source").args([
            &info,
            image,
            &format!("{out}/registry.log"),
            &provenance,
        ]))?;
        for commit in [base.as_str(), refresh] {
            run(host
                .command("git")
                .args(["cat-file", "-e", &format!("{commit}^{{commit}}")]))?;
        }
        if read(host.command("git").args([
            "diff",
            "--name-only",
            &base,
            refresh,
            "--",
            "kio-rs/src",
            "kio-rs/build.rs",
            "kio-rs/Cargo.toml",
            "kio-rs/Cargo.lock",
        ]))?
        .is_empty()
        {
            return Err("refresh commit must change compiler inputs from image source".into());
        }
        self.phase(
            "checkout",
            &["git", "clone", "--local", "--no-checkout", repo, checkout],
        )?;
        let switch = |rev: &str| {
            run(host
                .command("git")
                .args(["-C", checkout, "checkout", "--detach", rev]))
        };
        switch(&base)?;
        run(host.driver("prepare").args([
            repo, checkout, control, image, name, cpus, memory, server, editor, &base, refresh,
        ]))?;
        let config = format!("{control}/devcontainer.json");
        let workspace = ["--workspace-folder", checkout, "--config", &config];
        let up = |phase: &str, extra: &[&str]| {
            self.phase(
                phase,
                &[
                    &["devcontainer", "up"][..],
                    &workspace,
                    extra,
                    &["--skip-post-attach", "--log-format", "json"],
                ]
                .concat(),
            )
        };
        up("create", &[])?;
        let id = read(
            host.command("docker")
                .args(["inspect", "--format", "{{.Id}}", name]),
        )?;
        container_id(&id)?.ok_or("missing created container ID")?;
        self.inspect(&["inspect", &id], "control/container-created.json")?;
        run(host.driver("container-image").args([
            &info,
            &format!("{control}/container-created.json"),
            &provenance,
        ]))?;
        run(host.driver("hooks").arg(format!("{out}/create.log")))?;
        let target = [&["--container-id", id.as_str()][..], &workspace].concat();
        let exec = |name: &str, args: &[&str]| {
            self.phase(
                name,
                &[&["devcontainer", "exec"][..], &target, args].concat(),
            )
        };
        let hooks = |phase: &str, extra: &[&str]| {
            self.phase(
                phase,
                &[
                    &["devcontainer", "run-user-commands"][..],
                    &target,
                    extra,
                    &["--log-format", "json"],
                ]
                .concat(),
            )
        };
        let attach = |stage: &str| -> Result<()> {
            hooks(&format!("{stage}-attach"), &[])?;
            exec(
                &format!("{stage}-editor"),
                &["xvfb-run", "-a", "node", DRIVER, "editor", stage],
            )?;
            self.inspect(&["inspect", &id], &format!("{stage}-container.json"))?;
            run(host
                .command("devcontainer")
                .arg("exec")
                .args(&target)
                .args(["node", DRIVER, "resources", stage]))
        };
        exec("tools", &["node", DRIVER, "tools", &base])?;
        exec("server", &["node", DRIVER, "server"])?;
        attach("first")?;
        self.phase("restart", &["docker", "restart", &id])?;
        up("reconnect", &["--expect-existing-container"])?;
        attach("reconnect")?;
        switch(refresh)?;
        hooks("refresh", &["--prebuild"])?;
        run(host
            .driver("hooks")
            .args([&format!("{out}/refresh.log"), "update"]))?;
        exec("refresh-tools", &["node", DRIVER, "tools", refresh])?;
        attach("refreshed")?;
        exec(
            "injection",
            &["xvfb-run", "-a", "node", DRIVER, "injection"],
        )
    }

    fn remove(&self, suffix: &str) -> Result<()> {
        let label = format!("label=kio.acceptance={}{}", self.name, suffix);
        let target = read(self.host.driver("docker").args([
            "ps",
            "--all",
            "--no-trunc",
            "--quiet",
            "--filter",
            &label,
        ]))?;
        let Some(id) = container_id(&target)? else {
            return Ok(());
        };
        let mut inspection = Ok(());
        if suffix.is_empty() {
            // An unavailable cgroup sample is unknown. Neither it nor an
            // inspection failure may prevent the removal attempt.
            let resources = || -> Result<()> {
                let file = File::create(format!("{}/resources-final-raw.log", self.out))?;
                run(self
                    .host
                    .driver("docker")
                    .args([
                        "exec",
                        "--user",
                        "vscode",
                        id,
                        "/bin/cat",
                        "/sys/fs/cgroup/memory.peak",
                        "/sys/fs/cgroup/memory.events",
                        "/sys/fs/cgroup/memory.max",
                        "/sys/fs/cgroup/cpu.max",
                    ])
                    .stderr(file.try_clone()?)
                    .stdout(file))
            };
            if let Err(e) = resources() {
                eprintln!("final cgroup sample unavailable: {e}");
            }
            inspection = (|| -> Result<()> {
                run(self
                    .host
                    .driver("docker")
                    .args(["inspect", id])
                    .stdout(File::create(format!("{}/container-final.json", self.out))?))
            })();
        }
        let removal = read(self.host.driver("docker").args(["rm", "-f", id]));
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{}/cleanup.log", self.out))?;
        writeln!(
            log,
            "{id}: {}",
            removal.as_deref().unwrap_or("removal failed")
        )?;
        removal?;
        inspection
    }

    pub fn cleanup(&self) -> Result<()> {
        self.remove("").and(self.remove("-uid"))
    }

    pub fn finish(&self) -> Result<()> {
        let log = fs::read_to_string(Path::new(self.out).join("phases.jsonl"))?;
        validate_phases(&log)?;
        run(self.host.driver("finish").arg(self.out))
    }
}

fn container_id(id: &str) -> Result<Option<&str>> {
    if id.is_empty() {
        return Ok(None);
    }
    if id.len() != 64 || !id.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')) {
        return Err("ambiguous container ownership".into());
    }
    Ok(Some(id))
}

fn validate_phases(log: &str) -> Result<()> {
    let mut rows = log.lines();
    for name in PHASES {
        let row: serde_json::Value =
            serde_json::from_str(rows.next().ok_or_else(|| format!("missing phase {name}"))?)?;
        if row["phase"] != name
            || row["code"] != 0
            || row["interrupted"] != false
            || !row["signal"].is_null()
            || !row["cleanupError"].is_null()
        {
            return Err(format!("expected successful phase {name}").into());
        }
    }
    if rows.next().is_some() {
        return Err("unexpected extra acceptance phase".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleanup_only_accepts_a_single_complete_docker_id() {
        let id = "a".repeat(64);
        assert_eq!(container_id("").unwrap(), None);
        assert_eq!(container_id(&id).unwrap(), Some(id.as_str()));
        for invalid in [&id[..12], &format!("{id}\n{id}"), "unknown", "--all"] {
            assert!(container_id(invalid).is_err());
        }
    }

    #[test]
    fn require_every_successful_phase_in_order() {
        let rows = PHASES.map(|phase| {
            serde_json::json!({"phase":phase,"code":0,"interrupted":false}).to_string()
        });
        let good = rows.join("\n");
        validate_phases(&good).unwrap();
        let mut swapped = rows.clone();
        swapped.swap(10, 11);
        for bad in [
            rows[1..].join("\n"),
            swapped.join("\n"),
            format!("{good}\n{good}"),
            good.replacen("\"code\":0", "\"code\":1", 1),
            good.replace("false", "true"),
            good.replace("\"phase\":", "\"signal\":\"SIGTERM\",\"phase\":"),
        ] {
            assert!(validate_phases(&bad).is_err(), "{bad}");
        }
    }
}
