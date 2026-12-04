use std::{
    fs,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Local};
use clap::ArgMatches;
use log::debug;

use crate::{Error, util::time_or_interval_string_to_time};

use crate::Result;

pub struct ConvertedArgs {
    pub matches: ArgMatches,
    pub file_list: Vec<PathBuf>,
    pub begin: Option<DateTime<Local>>,
    pub end: Option<DateTime<Local>>,
    pub mask: Option<String>,
    pub verbose: bool,
    pub print_details: bool,
    pub before_context: usize,
    pub after_context: usize,
}

impl ConvertedArgs {
    pub fn parse_from_matches(val: ArgMatches) -> Result<Self> {
        // Parse begin / end flags
        let begin = if let Some(begin_str) = val.get_one::<String>("begin") {
            Some(time_or_interval_string_to_time(begin_str, None)?)
        } else {
            None
        };

        let end = if let Some(end_str) = val.get_one::<String>("end") {
            Some(time_or_interval_string_to_time(end_str, None)?)
        } else {
            None
        };

        let mask = val
            .get_one::<String>("mask")
            .map(std::borrow::ToOwned::to_owned);

        let context = val.get_one::<usize>("context").copied().unwrap_or(0);
        let before_context = val
            .get_one::<usize>("before-context")
            .copied()
            .unwrap_or(context);
        let after_context = val
            .get_one::<usize>("after-context")
            .copied()
            .unwrap_or(context);

        // Initialize logger based on verbose flag
        let mut verbose = false;
        env_logger::Builder::from_default_env()
            .filter_level(if val.get_flag("debug") {
                verbose = true;
                debug!("Running in debug mode.");
                log::LevelFilter::Debug
            } else {
                log::LevelFilter::Info
            })
            .init();

        Ok(ConvertedArgs {
            file_list: vec![],
            begin,
            end,
            mask,
            matches: val,
            verbose,
            print_details: true,
            before_context,
            after_context,
        })
    }

    pub fn expand_dirs(mut self) -> Result<Self> {
        if let Some((_, sub_matches)) = self.matches.subcommand() {
            let paths = sub_matches
                .get_many::<PathBuf>("PATH")
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            let file_list_to_add = ConvertedArgs::expand_paths_helper(paths)?;
            self.file_list.extend(file_list_to_add);
            if let Some((_, sub_sub_matches)) = sub_matches.subcommand() {
                let paths = sub_sub_matches
                    .get_many::<PathBuf>("PATH")
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>();
                let file_list_to_add = ConvertedArgs::expand_paths_helper(paths)?;
                self.file_list.extend(file_list_to_add);
            }
        }

        Ok(self)
    }

    fn expand_paths_helper(path: Vec<&PathBuf>) -> Result<Vec<PathBuf>> {
        let mut result: Vec<PathBuf> = vec![];
        for p in path {
            if p.is_file() {
                result.push(p.clone());
            } else if p.is_dir() {
                Self::expand_dir(p, &mut result)?;
            } else {
                return Err(Error::FileDoesNotExist { path: p.clone() });
            }
        }
        Ok(result)
    }

    /// Collects log files from `dir`, descending into subdirectories. Hidden
    /// entries (such as macOS `.DS_Store`) are skipped, as they are never logs
    /// and would otherwise abort the run with a parse error.
    fn expand_dir(dir: &Path, result: &mut Vec<PathBuf>) -> Result<()> {
        debug!("Expanding directory: {}", dir.display());
        let mut entries = fs::read_dir(dir)?
            .map(|entry| entry.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        entries.sort();
        for path in entries {
            let hidden = path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
            if hidden {
                debug!("Skipping hidden entry: {}", path.display());
            } else if path.is_dir() {
                Self::expand_dir(&path, result)?;
            } else {
                result.push(path);
            }
        }
        Ok(())
    }
}

// #[cfg(test)]
// mod tests {
//     use super::*;

//     #[test]
//     fn test_zip_list() -> Result<()> {
//         let mut input_files: Vec<String> = vec![];
//         input_files.push("./testdata/pgbadger".to_string());
//         let cli: Cli = Cli {
//             verbose: false,
//             timestamp_mask: None,
//             begin: None,
//             end: None,
//             command: crate::Commands::Errors {
//                 min_severity: "F".to_string(),
//                 subcommand: None,
//                 input_files: vec![],
//             },
//         };
//         let convert_args: ConvertedArgs = cli.into();
//         let convert_args = convert_args.expand_dirs()?;

//         // TODO Add checks for expanded list to have appropriate file names and do not contain archive names
//         println!("File list: {:?}", convert_args.file_list);

//         Ok(())
//     }
// }
