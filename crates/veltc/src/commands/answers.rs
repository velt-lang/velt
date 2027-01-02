//! Answers to what `velt` asks the compiler ([`Question`]), on stdout.

use std::path::Path;
use std::process::ExitCode;

use super::test::member_stamp;
use super::{doctor, playground, target_packs};
use crate::cli::Question;

/// Print the answer to `question`.
pub fn answer(question: &Question) -> Result<ExitCode, String> {
    match question {
        Question::ToolchainInfo => println!(
            "{}",
            serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "commit": env!("VELT_GIT_HASH"),
                "releaseTag": env!("VELT_RELEASE_TAG"),
                "host": velt_codegen_cl::host_triple(),
                "std": velt_loader::std_root()
                    .map_or(String::new(), |dir| dir.to_string_lossy().into_owned()),
            })
        ),
        Question::Doctor => println!("{}", doctor::report()),
        Question::TargetPacks => println!("{}", target_packs::packs()?),
        Question::CheckTargetPack { dir, target } => {
            if let Some(problem) = target_packs::problem(dir, target) {
                println!("{problem}");
            }
        }
        Question::UnchangedTests { dirs, args } => {
            let passed = |dir: &Path| member_stamp::up_to_date(dir, args);
            for dir in dirs {
                match passed(dir) {
                    Some(tests) => println!("{tests}"),
                    None => println!("-"),
                }
            }
        }
        Question::Publishable => {
            let here = std::env::current_dir().map_err(|e| e.to_string())?;
            let refused = velt_loader::unpublishable(&here)?;
            if !refused.is_empty() {
                eprintln!("{}", refused.join("\n"));
                return Ok(ExitCode::from(1));
            }
        }
        Question::Packages => println!("{}", super::tools::packages()?),
        Question::Tool { file, output } => return Ok(super::tools::build(file, output)),
        Question::PlaygroundGlue => print!("{}", playground::GLUE),
        Question::PlaygroundBuild { dir, release } => {
            if let Err(diagnostics) = playground::build(dir, *release) {
                eprintln!("{}", diagnostics.trim_end());
                return Ok(ExitCode::from(1));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
