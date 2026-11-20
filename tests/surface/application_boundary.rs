use std::fs;
use std::path::{Path, PathBuf};

#[test]
fn default_weavatrix_has_no_process_network_or_source_write_path() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut rust_sources = Vec::new();
    collect_rust_sources(&root.join("src"), &mut rust_sources);
    // Nothing in this crate opens a socket or links a native parser - the CLI
    // included.
    let banned_everywhere = [
        "std::net::",
        "TcpStream",
        "UdpSocket",
        "File::create(",
        "OpenOptions",
        "tree_sitter",
    ];
    // `git_fetch` is the one operation that launches a process, and the
    // process is Git. The launch is one call in one file; a second launcher
    // anywhere else in the crate, the CLI included, fails here.
    let process_markers = ["std::process::Command", "Command::new("];
    // The library writes and deletes in exactly one place: the fetch cache
    // that `git_fetch` owns, outside every analyzed repository. The CLI
    // writes exactly one thing: the report a person asked for by name on the
    // command line. Publishing a document is an explicit act by a person,
    // never a side effect of a query. `search_code` creates the directory of
    // its on-disk index under the user's home, again outside the repository,
    // and the search crate fills it. No other write or delete path exists.
    let write_markers = ["fs::write(", "create_dir"];
    let delete_markers = ["remove_file(", "remove_dir"];
    let cli = root.join("src").join("main.rs");
    let fetch = root.join("src/operations/history/fetch");
    let git_launcher = fetch.join("launch.rs");
    let fetch_cache = fetch.join("cache.rs");
    let search_index = root.join("src/operations/source/index.rs");
    let (mut launchers, mut writers, mut deleters) = (Vec::new(), Vec::new(), Vec::new());
    for path in rust_sources {
        let source = fs::read_to_string(&path).unwrap();
        // Unit-test fixtures may create temporary files. Every production
        // module keeps its `#[cfg(test)]` module last, so only the compiled
        // production prefix participates in this runtime-boundary check.
        let production_source = source.split("#[cfg(test)]").next().unwrap_or(&source);
        for marker in banned_everywhere {
            assert!(
                !production_source.contains(marker),
                "{} contains forbidden Weavatrix marker {marker}",
                path.display()
            );
        }
        let has = |markers: &[&str]| {
            markers
                .iter()
                .any(|marker| production_source.contains(marker))
        };
        if has(&process_markers) {
            assert_eq!(
                production_source.matches("Command::new(").count(),
                1,
                "{} launches more than one process",
                path.display()
            );
            assert!(
                production_source.contains("Command::new(\"git\")"),
                "{} launches something other than git",
                path.display()
            );
            launchers.push(path.clone());
        }
        if has(&write_markers) {
            writers.push(path.clone());
        }
        if has(&delete_markers) {
            deleters.push(path.clone());
        }
    }
    assert_eq!(
        launchers,
        vec![git_launcher],
        "git_fetch's launcher is the only place a process is started"
    );
    assert_eq!(
        writers,
        vec![cli, fetch_cache.clone(), search_index],
        "the CLI, the fetch cache and the search index home are the only write paths"
    );
    assert_eq!(
        deleters,
        vec![fetch_cache],
        "the fetch cache is the only place the crate deletes"
    );
}

#[test]
fn offline_engine_contains_no_vulnerability_or_malware_scanner() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut rust_sources = Vec::new();
    collect_rust_sources(&root.join("src"), &mut rust_sources);
    for path in rust_sources {
        let source = fs::read_to_string(&path).unwrap().to_ascii_lowercase();
        for marker in ["malware", "vulnerab", "advisory", "osv"] {
            assert!(
                !source.contains(marker),
                "{} contains offline security-scanner marker {marker}",
                path.display()
            );
        }
    }
}

#[test]
fn graph_is_an_external_package_boundary() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    // What this guards is the boundary, not a version number: the graph and
    // the scanner arrive from the registry rather than being vendored or
    // reached through a sibling directory. Pinning the exact version made a
    // routine upgrade fail a test about architecture, which taught nothing.
    for crate_name in ["weavatrix-graph", "weavatrix-scan"] {
        assert!(
            manifest.contains(&format!("{crate_name} = \"")),
            "{crate_name} must be declared as a registry dependency"
        );
        assert!(
            !manifest.contains(&format!("path = \"../{crate_name}\"")),
            "{crate_name} must not be reached through a sibling directory"
        );
    }
    assert!(manifest.contains("weavatrix-memory ="));
    assert!(!root.join("src/graph.rs").exists());
    assert!(!root.join("src/scan.rs").exists());
}

#[test]
fn default_lockfile_has_no_native_parser_or_search_engine() {
    let lockfile =
        fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock")).unwrap();
    assert!(lockfile.contains("name = \"weavatrix-graph\""));
    assert!(lockfile.contains("name = \"weavatrix-memory\""));
    assert!(lockfile.contains("name = \"weavatrix-scan\""));
    for package in ["cc", "ignore", "tree-sitter", "tree-sitter-rust"] {
        assert!(
            !lockfile.contains(&format!("name = \"{package}\"")),
            "Cargo.lock unexpectedly contains {package}"
        );
    }
}

fn collect_rust_sources(directory: &Path, output: &mut Vec<PathBuf>) {
    let mut entries = fs::read_dir(directory)
        .unwrap()
        .collect::<std::io::Result<Vec<_>>>()
        .unwrap();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_none_or(|name| name != "tests") {
                collect_rust_sources(&path, output);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs")
            && path.file_stem().is_none_or(|stem| stem != "tests")
        {
            output.push(path);
        }
    }
}
