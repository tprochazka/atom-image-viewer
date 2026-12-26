use std::{path::Path, process::Command};

fn numeric_version(value: &str) -> Option<[u16; 3]> {
    let mut parts = value.split('.');
    let mut version = [0; 3];
    for component in &mut version {
        let part = parts.next()?;
        if part.is_empty()
            || (part.len() > 1 && part.starts_with('0'))
            || !part.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        *component = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

fn release_tag(tag: &str) -> Option<([u16; 3], bool, usize, &str, &str)> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    if let Some((number, beta)) = version.split_once("-beta.") {
        let number = numeric_version(number)?;
        if beta.is_empty()
            || beta.starts_with('0')
            || !beta.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        // Compare decimal ordinals by length and then by digits, without an integer limit.
        return Some((number, false, beta.len(), beta, version));
    }
    Some((numeric_version(version)?, true, 0, "", version))
}

fn resolve_from_tags(baseline: &str, exact: &str, reachable: &str) -> Result<String, String> {
    if let Some((_, _, _, _, version)) = exact.lines().filter_map(release_tag).max() {
        return Ok(version.to_owned());
    }
    let baseline = numeric_version(baseline.strip_suffix("-dev").unwrap_or(baseline))
        .ok_or_else(|| format!("Invalid Cargo version baseline: {baseline}"))?;
    let mut version = baseline;
    if let Some((mut latest, _, _, _, _)) = reachable.lines().filter_map(release_tag).max()
        && latest >= baseline
    {
        latest[2] = latest[2].checked_add(1).ok_or_else(|| {
            "The release patch cannot be incremented. Raise the Cargo baseline.".to_owned()
        })?;
        version = latest;
    }
    let [major, minor, patch] = version;
    Ok(format!("{major}.{minor}.{patch}-dev"))
}

pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn resolve(root: &Path, baseline: &str, use_exact_tag: bool) -> Result<String, String> {
    // Exported sources can build independently of Git. Release builders pin
    // the resolved version before exporting the source tree.
    if git(root, &["rev-parse", "--verify", "HEAD"]).is_none() {
        return resolve_from_tags(baseline, "", "");
    }
    let exact = if use_exact_tag {
        git(root, &["tag", "--points-at", "HEAD"])
            .ok_or_else(|| "Could not read Git tags on HEAD.".to_owned())?
    } else {
        String::new()
    };
    let reachable = git(root, &["tag", "--merged", "HEAD"])
        .ok_or_else(|| "Could not read Git tags reachable from HEAD.".to_owned())?;
    resolve_from_tags(baseline, &exact, &reachable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_full_tags_and_uses_semantic_order() {
        assert_eq!(
            resolve_from_tags("0.2.0-dev", "v0.1.46-beta.2\n0.1.46-beta.10", "").unwrap(),
            "0.1.46-beta.10"
        );
        assert_eq!(
            resolve_from_tags("0.2.0-dev", "0.1.46-beta.10\nv0.1.46", "").unwrap(),
            "0.1.46"
        );
        assert_eq!(
            resolve_from_tags("0.2.0-dev", "v0.1.46-beta.18446744073709551616", "").unwrap(),
            "0.1.46-beta.18446744073709551616"
        );
    }

    #[test]
    fn advances_the_latest_reachable_release_or_uses_a_higher_baseline() {
        assert_eq!(
            resolve_from_tags("0.1.46-dev", "", "ignore\n0.1.46-beta.1\nv0.1.9").unwrap(),
            "0.1.47-dev"
        );
        assert_eq!(
            resolve_from_tags("0.2.0-dev", "", "v0.1.99").unwrap(),
            "0.2.0-dev"
        );
        assert_eq!(
            resolve_from_tags("0.1.46-dev", "", "").unwrap(),
            "0.1.46-dev"
        );
        assert!(resolve_from_tags("0.1.46-dev", "", "0.1.65535").is_err());
    }
}
