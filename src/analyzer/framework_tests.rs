//! Framework facts that only the whole pipeline can join across files.
//! The cases write temporary repositories, so they stay behind the test gate.

#[cfg(test)]
mod cases {
    use crate::analyzer::Analyzer;
    use std::fs;
    use weavatrix_graph::EdgeKind;

    #[test]
    fn next_fastapi_and_swift_share_one_health_endpoint() {
        let root = std::env::temp_dir().join(format!(
            "weavatrix-frameworks-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("web/app/health")).unwrap();
        fs::create_dir_all(root.join("api")).unwrap();
        fs::create_dir_all(root.join("ios")).unwrap();
        fs::write(
            root.join("web/package.json"),
            r#"{"name":"site","dependencies":{"next":"15.0.0"}}"#,
        )
        .unwrap();
        fs::write(
            root.join("web/app/health/route.ts"),
            "export function GET() { return new Response(\"ok\"); }\n",
        )
        .unwrap();
        fs::write(
        root.join("api/main.py"),
        "from fastapi import FastAPI\napp = FastAPI()\n@app.get(\"/health\")\ndef health():\n    return {}\n",
    ).unwrap();
        fs::write(
        root.join("ios/Client.swift"),
        "func check() {\n  _ = endpoint(pairing, path: \"/health\")\n  request.httpMethod = \"GET\"\n}\n",
    ).unwrap();
        let snapshot = Analyzer::default().analyze(&root).unwrap();
        let _ = fs::remove_dir_all(&root);
        let health = snapshot
            .nodes
            .iter()
            .filter(|node| node.label == "GET /health")
            .count();
        assert_eq!(health, 1, "one shared endpoint, got {snapshot:?}");
        let id = snapshot
            .nodes
            .iter()
            .find(|node| node.label == "GET /health")
            .unwrap()
            .id
            .clone();
        let kinds = snapshot
            .edges
            .iter()
            .filter(|edge| edge.target == id || edge.source == id)
            .map(|edge| edge.kind.clone())
            .collect::<Vec<_>>();
        assert!(kinds.contains(&EdgeKind::Exposes), "{kinds:?}");
        assert!(kinds.contains(&EdgeKind::Consumes), "{kinds:?}");
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|node| node.label == "FRAMEWORK next"),
            "Next must be a framework node"
        );
    }

    #[test]
    fn studio_spec_files_share_one_native_project() {
        let root = std::env::temp_dir().join(format!(
            "weavatrix-native-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(
        root.join("CMakeLists.txt"),
        "cmake_minimum_required(VERSION 3.16)\nproject(GrantTap)\nfind_package(Qt6)\npybind11_add_module(granttap native.cpp)\n",
    )
    .unwrap();
        fs::write(root.join("Makefile"), "$(CXX)\n").unwrap();
        fs::write(root.join("conanfile.txt"), "[requires]\nqt/6.5\n").unwrap();
        fs::write(root.join("meson.build"), "project('GrantTap')\n").unwrap();
        fs::write(root.join("native.cpp"), "#include <pybind11/pybind11.h>\n").unwrap();
        fs::write(root.join("bind.py"), "import pybind11\n").unwrap();
        let snapshot = Analyzer::default().analyze(&root).unwrap();
        let _ = fs::remove_dir_all(&root);
        let n = |l: &str| snapshot.nodes.iter().filter(|node| node.label == l).count();
        assert_eq!(n("FRAMEWORK pybind11"), 1, "{:?}", snapshot.nodes);
        assert_eq!(n("APP GrantTap"), 1);
        assert_eq!(n("FRAMEWORK cmake"), 1);
        assert_eq!(n("FRAMEWORK qt"), 1);
        assert_eq!(n("FRAMEWORK make"), 1);
        assert_eq!(n("FRAMEWORK conan"), 1);
        assert_eq!(n("FRAMEWORK meson"), 1);
    }
}
