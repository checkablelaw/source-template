//! Finish a prepared source-core release after checkablelaw/actions has committed its lock.
use checkable_source::sha256;
use std::error::Error;
use std::path::Path;
use std::process::Command;
use std::{env, fs};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

// The exact caller template embedded by check source init and update, before filling its pin.
const CALLER: &str = "af7d2ea34bd5a961c9046cf296dbbee7f4a191dd23651d53414b65b90d6e648c";

fn git(repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .current_dir(repo)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned().into());
    }
    Ok(output.stdout)
}

fn metadata(actions: &Path, commit: &str, lock: &[u8]) -> Result<String> {
    if commit.len() != 40
        || !commit
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || git(actions, &["cat-file", "-t", commit])? != b"commit\n"
    {
        return Err("expected a full lowercase checkablelaw/actions commit".into());
    }
    let version = env!("CARGO_PKG_VERSION");
    let path = format!("source-check/cores/{version}.lock");
    let blob = |path: &str| git(actions, &["cat-file", "blob", &format!("{commit}:{path}")]);
    if blob(&path)? != lock {
        return Err(format!("Source.lock differs from {commit}:{path}").into());
    }
    // A later documentation commit can contain the same lock without being its approved pin.
    let added = git(
        actions,
        &[
            "diff-tree",
            "--no-commit-id",
            "--diff-filter=A",
            "--name-only",
            "-r",
            commit,
            "--",
            &path,
        ],
    )?;
    if added != format!("{path}\n").as_bytes() {
        return Err(format!(
            "expected the commit that added {path} and its parent in the checkout"
        )
        .into());
    }
    if sha256(&blob("source-check/caller.yml")?) != CALLER {
        return Err("source-check/caller.yml differs from the official CLI caller".into());
    }
    blob(".github/workflows/source-check.yml")?;
    let digest = sha256(lock);
    Ok(format!(
        "format = 1\n\n[source-check]\ncommit = \"{commit}\"\nlock_sha256 = \"{digest}\"\n"
    ))
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    let [_, prepared, actions, commit, output] = args.as_slice() else {
        return Err(
            "usage: package_release PREPARED ACTIONS_CHECKOUT ACTIONS_COMMIT NEW_OUTPUT".into(),
        );
    };
    let prepared = Path::new(prepared);
    let lock = fs::read_to_string(prepared.join("Source.lock"))?;
    let named = metadata(Path::new(actions), commit, lock.as_bytes())?;
    let version = env!("CARGO_PKG_VERSION");
    let name = format!("source-core-{version}");
    let expected = format!("version = \"{version}\"");
    if !lock.lines().any(|line| line == expected) {
        return Err("Source.lock names another version".into());
    }
    let mut assets = Vec::new();
    for target in ["aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl"] {
        let file = format!("{name}-{target}");
        let bytes = fs::read(prepared.join(&file))?;
        let expected = format!("{target} = \"{}\"", sha256(&bytes));
        if !lock.lines().any(|line| line == expected) {
            return Err(format!("{file} differs from Source.lock").into());
        }
        assets.push((file, bytes));
    }
    let output = Path::new(output);
    fs::create_dir(output)?;
    let release = output.join(&name);
    fs::create_dir(&release)?;
    for file in ["LICENSE", "NOTICE", "THIRD-PARTY-LICENSES.txt"] {
        fs::copy(prepared.join(file), release.join(file))?;
    }
    for (file, bytes) in assets {
        let path = release.join(file);
        fs::write(&path, bytes)?;
        #[cfg(unix)]
        fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    }
    fs::write(release.join("Source.lock"), lock)?;
    fs::write(release.join("source-check.toml"), named)?;
    let status = Command::new("tar")
        .current_dir(output)
        .args([
            "--sort=name",
            "--mtime=@0",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "-czf",
            &format!("{name}.tar.gz"),
            &name,
        ])
        .status()?;
    if !status.success() {
        return Err("could not package source-core".into());
    }
    Ok(())
}

#[test]
fn only_the_commit_introducing_the_exact_lock_and_official_caller_can_name_the_check() -> Result<()>
{
    let repo = env::temp_dir().join(format!("release-{}", std::process::id()));
    fs::create_dir(&repo)?;
    git(&repo, &["init", "-q"])?;
    let commit = || -> Result<String> {
        git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "test",
            ],
        )?;
        Ok(String::from_utf8(git(&repo, &["rev-parse", "HEAD"])?)?
            .trim()
            .into())
    };
    commit()?;
    fs::create_dir_all(repo.join("source-check/cores"))?;
    fs::create_dir_all(repo.join(".github/workflows"))?;
    fs::write(
        repo.join(".github/workflows/source-check.yml"),
        "on: workflow_call\n",
    )?;
    let path = format!("source-check/cores/{}.lock", env!("CARGO_PKG_VERSION"));
    fs::write(repo.join(path), "abc")?;
    let caller = repo.join("source-check/caller.yml");
    fs::write(&caller, "changed")?;
    git(&repo, &["add", "source-check", ".github/workflows"])?;
    let wrong = commit()?;
    assert!(
        metadata(&repo, &wrong, b"abc")
            .unwrap_err()
            .to_string()
            .contains("caller.yml")
    );
    git(&repo, &["reset", "--soft", "HEAD^"])?;
    fs::write(
        &caller,
        "name: Source check\non:\n  push:\n  pull_request:\n  workflow_dispatch:\npermissions:\n  contents: read\njobs:\n  checkable-law:\n    uses: checkablelaw/actions/.github/workflows/source-check.yml@<full commit>\n",
    )?;
    git(&repo, &["add", "source-check/caller.yml"])?;
    let pin = commit()?;
    assert_eq!(
        metadata(&repo, &pin, b"abc")?,
        format!(
            "format = 1\n\n[source-check]\ncommit = \"{pin}\"\nlock_sha256 = \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"\n"
        )
    );
    assert!(metadata(&repo, &pin, b"abc\n").is_err());
    assert!(metadata(&repo, &commit()?, b"abc").is_err());
    fs::remove_dir_all(repo)?;
    Ok(())
}
