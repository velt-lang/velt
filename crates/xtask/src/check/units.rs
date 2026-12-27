//! `--part units`: goldens built from std's unit on disk, as `velt cache warm` makes it and a
//! user's debug builds take it. The unit is made here, in the job that uses it, never taken from
//! another run's: one that another commit made could hide what this one breaks.

use std::path::Path;
use std::process::Command;

use super::{exe, target_dir, Gate};

/// Which goldens `VELT_UNITS_SHARD` names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Shard {
    /// `sample`, a train's: the goldens std's unit changes most and a sixteenth of the others
    /// with async code, another one each day (`golden_units`): as a debug build makes them from the
    /// unit, then again with `VELT_UNITS=auto`, where the driver takes the unit if that pays.
    Sample,
    /// `<i>/<n>`: the i-th of n shards of every golden, each program built from the unit.
    Every(String),
    /// `installed-<i>/<n>`: the i-th of n shards of every golden, as debug builds make them with an
    /// installed `velt` and `VELT_UNITS=auto`: the build cache filled by `velt cache warm --all`, so
    /// that std's functions come from its objects, and each program built twice, from what the
    /// first build left too. The other runs start from an empty cache, and none of them sees a
    /// fault that needs a full one.
    Installed(String),
}

/// `VELT_UNITS_SHARD`; every golden without it.
fn from_env() -> Result<Shard, String> {
    parse(std::env::var("VELT_UNITS_SHARD").ok().as_deref())
}

fn parse(value: Option<&str>) -> Result<Shard, String> {
    let shard = value.unwrap_or("1/1");
    if shard == "sample" {
        return Ok(Shard::Sample);
    }
    let (installed, part) = match shard.strip_prefix("installed-") {
        Some(part) => (true, part),
        None => (false, shard),
    };
    let numbers = (part.split_once('/'))
        .and_then(|(i, n)| Some((i.parse::<usize>().ok()?, n.parse::<usize>().ok()?)));
    match numbers {
        Some((i, n)) if i >= 1 && i <= n && installed => Ok(Shard::Installed(part.into())),
        Some((i, n)) if i >= 1 && i <= n => Ok(Shard::Every(part.into())),
        _ => Err(format!(
            "VELT_UNITS_SHARD=`{shard}` is not `sample`, <i>/<n> or installed-<i>/<n>"
        )),
    }
}

/// The directory of the unit a run makes, relative to `target`, and of its build cache where it
/// fills one of its own ([`Shard::Installed`]).
const UNIT: &str = "golden-units";
const CACHE: &str = "golden-units-cache";

/// Goldens with the `http-server` of this tree, one for each set of its modules that such goldens import:
/// their checks make the units of std with that package in it, which all the others start from. One
/// that none of them serves fails, and belongs here.
const SERVERS: &[&str] = &["serve_shared_state", "websocket_idle_close"];

/// Makes the golden test `goldens` check `shard` from the unit in `unit`.
fn from_the_unit(goldens: &mut Command, shard: &Shard, modes: Option<&str>, unit: &Path) {
    // What selects goldens or passes them by identity in the other runs is not this one's.
    for var in [
        "VELT_GOLDEN",
        "VELT_GOLDEN_FILE",
        "VELT_GOLDEN_SHARD",
        "VELT_GOLDEN_PASSED",
        "VELT_GOLDEN_RECORD",
        crate::changed_first::VAR,
    ] {
        goldens.env_remove(var);
    }
    goldens.env("VELT_UNITS_DISK", unit);
    match shard {
        Shard::Sample => goldens
            .env("VELT_UNITS", "always")
            .env("VELT_GOLDEN_UNITS", "sample")
            .env("VELT_GOLDEN_MODES", "debug"),
        Shard::Every(shard) => {
            if let Some(modes) = modes {
                goldens.env("VELT_GOLDEN_MODES", modes);
            }
            goldens
                .env("VELT_UNITS", "always")
                .env("VELT_GOLDEN_UNITS", "all")
                .env("VELT_GOLDEN_SHARD", shard)
        }
        Shard::Installed(shard) => {
            as_users_have_it(goldens);
            goldens
                .env("VELT_GOLDEN_UNITS", "all")
                .env("VELT_GOLDEN_SHARD", shard)
                .env("VELT_GOLDEN_MODES", "debug")
        }
    };
}

/// Makes the golden test `goldens` build from the unit where it pays, as a user's debug builds do
/// with nothing set (`VELT_UNITS=auto` has release builds do so too), every program again.
fn as_users_have_it(goldens: &mut Command) {
    goldens
        .env("VELT_UNITS", "auto")
        // The program is compiled again, not the executable of the run before used.
        .env("VELT_BUILD_STAMP", "off");
}

impl Gate<'_> {
    /// Makes std's unit and checks the goldens of `VELT_UNITS_SHARD` from it (`test`: the golden test
    /// of an archive). The golden test
    /// fails when a program that should take the unit is built without it.
    pub(super) fn goldens_from_the_unit(
        &mut self,
        ws: &[String],
        test: Option<&str>,
        modes: Option<&str>,
    ) -> Result<(), String> {
        let shard = &from_env()?;
        let mut goldens = super::goldens::golden_test(self.root, ws, test);
        let target = target_dir(self.root);
        let (unit, cache) = (target.join(UNIT), target.join(CACHE));
        for made in [&unit, &cache] {
            if !self.dry_run && made.exists() {
                std::fs::remove_dir_all(made).map_err(|e| format!("{}: {e}", made.display()))?;
            }
        }
        // As a user makes it. The other shards leave out the compiled functions it warms the
        // cache with, which take minutes and which the goldens' builds make as they go.
        let mut warm = Command::new(target.join("debug").join(exe("velt")));
        warm.args(["cache", "warm", "--all"])
            .env("VELT_UNITS_DISK", &unit);
        for var in ["VELT_UNITS", "VELT_UNITS_MAKE"] {
            warm.env_remove(var);
        }
        let installed = matches!(shard, Shard::Installed(_));
        if installed {
            warm.env("VELT_BUILD_CACHE", &cache);
            goldens.env("VELT_BUILD_CACHE", &cache);
        } else {
            warm.env("VELT_BUILD_CACHE", "off");
        }
        self.step("velt cache warm --all", &mut warm)?;
        for server in SERVERS {
            let mut packages = Command::new(target.join("debug").join(exe("velt")));
            packages
                .arg("check")
                .arg(format!("tests/golden/std/http_server/{server}.velt"))
                .current_dir(self.root)
                .env("VELT_UNITS_DISK", &unit)
                .env("VELT_UNITS", "2")
                .env("VELT_UNITS_PACKAGES", "all")
                .env("VELT_UNITS_MAKE", "1");
            match installed {
                true => packages.env("VELT_BUILD_CACHE", &cache),
                false => packages.env("VELT_BUILD_CACHE", "off"),
            };
            self.step(
                &format!("std's unit with {server}'s packages"),
                &mut packages,
            )?;
        }
        // Which a server's build without it then fails for. (The goldens have the package by its path,
        // where its files can be edited: only `all` takes such a one.)
        goldens
            .env("VELT_GOLDEN_PACKAGES", "http_server/")
            .env("VELT_UNITS_PACKAGES", "all");
        from_the_unit(&mut goldens, shard, modes, &unit);
        let which = match shard {
            Shard::Sample => "the day's sample".to_string(),
            Shard::Every(shard) => format!("shard {shard}"),
            Shard::Installed(shard) => format!("as installed, shard {shard}"),
        };
        let first = self.step(&format!("goldens from std's unit ({which})"), &mut goldens);
        let again = match shard {
            Shard::Every(_) => return first,
            Shard::Sample => {
                as_users_have_it(&mut goldens);
                "where it pays"
            }
            Shard::Installed(_) => "built again",
        };
        // Also after a red first pass: what only the second one shows is what it is for.
        let second = self.step(
            &format!("goldens from std's unit ({which}), {again}"),
            &mut goldens,
        );
        first.and(second)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shard_is_the_sample_or_a_part_of_every_golden() {
        assert_eq!(parse(None), Ok(Shard::Every("1/1".into())));
        assert_eq!(parse(Some("sample")), Ok(Shard::Sample));
        assert_eq!(parse(Some("4/4")), Ok(Shard::Every("4/4".into())));
        let installed = parse(Some("installed-1/2"));
        assert_eq!(installed, Ok(Shard::Installed("1/2".into())));
        for not in [
            "",
            "0/4",
            "5/4",
            "4",
            "a/4",
            "samples",
            "installed-3/2",
            "installed",
        ] {
            assert!(parse(Some(not)).is_err(), "{not}");
        }
    }

    #[test]
    fn a_shard_s_goldens_are_built_from_the_unit_made_here() {
        let env = |shard: &Shard, modes| {
            let mut test = Command::new("golden");
            test.env("VELT_GOLDEN_PASSED", "keys");
            from_the_unit(&mut test, shard, modes, Path::new("unit"));
            move |name: &str| -> Option<String> {
                let mut vars = test.get_envs();
                let (_, value) = vars.find(|(n, _)| *n == name)?;
                value.map(|v| v.to_string_lossy().into_owned())
            }
        };
        let sample = env(&Shard::Sample, None);
        assert_eq!(sample("VELT_UNITS").as_deref(), Some("always"));
        assert_eq!(sample("VELT_GOLDEN_UNITS").as_deref(), Some("sample"));
        assert_eq!(sample("VELT_GOLDEN_MODES").as_deref(), Some("debug"));
        let every = env(&Shard::Every("2/4".into()), Some("release"));
        assert_eq!(every("VELT_UNITS").as_deref(), Some("always"));
        assert_eq!(every("VELT_GOLDEN_UNITS").as_deref(), Some("all"));
        assert_eq!(every("VELT_GOLDEN_SHARD").as_deref(), Some("2/4"));
        assert_eq!(every("VELT_GOLDEN_MODES").as_deref(), Some("release"));
        let installed = env(&Shard::Installed("1/2".into()), None);
        assert_eq!(installed("VELT_UNITS").as_deref(), Some("auto"));
        assert_eq!(installed("VELT_GOLDEN_UNITS").as_deref(), Some("all"));
        assert_eq!(installed("VELT_GOLDEN_SHARD").as_deref(), Some("1/2"));
        assert_eq!(installed("VELT_BUILD_STAMP").as_deref(), Some("off"));
        for run in [&sample, &every, &installed] {
            assert_eq!(run("VELT_UNITS_DISK").as_deref(), Some("unit"));
            // A golden passed by the identity of another run would not be built.
            assert_eq!(run("VELT_GOLDEN_PASSED"), None);
        }
    }

    /// A train runs the sample on every OS, the nightly every golden, and a failed shard fails the
    /// job their callers see.
    #[test]
    fn trains_and_the_nightly_run_the_shards() {
        let read = |p: &str| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
            (std::fs::read_to_string(root.join(p)).unwrap()).replace("\r\n", "\n")
        };
        let ci = read("ci.yml");
        let queue = ci.split("\n  queue-golden:\n").nth(1).unwrap();
        let queue = queue.split("\n  # What the push to main").next().unwrap();
        assert!(
            queue.contains("      units_shards: '[\"sample\"]'\n"),
            "{queue}"
        );
        let nightly = read("nightly.yml");
        let every = nightly.split("\n  golden-units-every:\n").nth(1).unwrap();
        let shards = every.split("units_shards: '[\"").nth(1).unwrap();
        let shards: Vec<&str> = (shards.split("\"]'").next().unwrap())
            .split("\",\"")
            .collect();
        for (i, shard) in shards.iter().enumerate() {
            assert_eq!(*shard, format!("{}/{}", i + 1, shards.len()));
            assert_eq!(parse(Some(shard)), Ok(Shard::Every(shard.to_string())));
        }
        let goldens = read("queue-goldens.yml");
        for needed in [
            "          VELT_UNITS_SHARD: ${{ matrix.shard }}\n",
            "needs: [build, shard, wasm-shard, identity-shard, units-shard]\n",
            "[ \"$UNITS\" != true ] || [ \"$UNITS_SHARDS\" = success ] || exit 1\n",
        ] {
            assert_eq!(goldens.matches(needed).count(), 1, "`{needed}`");
        }
    }
}
