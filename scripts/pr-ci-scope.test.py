import importlib.util
import pathlib
import unittest

spec = importlib.util.spec_from_file_location("scope", pathlib.Path(__file__).with_name("pr-ci-scope.py"))
scope = importlib.util.module_from_spec(spec)
spec.loader.exec_module(scope)


class ScopeTest(unittest.TestCase):
    def test_docs_only(self):
        self.assertEqual(scope.classify(["README.md", ".virgo/project.yaml"]), set())

    def test_frontend(self):
        self.assertEqual(scope.classify(["apps/desktop/src/App.tsx"]), {"desktop"})

    def test_sync_web(self):
        self.assertEqual(scope.classify(["apps/sync-web/src/api.ts"]), {"sync_web"})

    def test_core_has_all_dependents(self):
        self.assertTrue(scope.RUST <= scope.classify(["crates/todo-core/src/reading.rs"]))

    def test_cli_api(self):
        self.assertEqual(scope.classify(["crates/todo-cli/src/serve.rs"]), {"cli", "desktop"})

    def test_sync_api(self):
        self.assertEqual(scope.classify(["crates/sync-server/src/lib.rs"]), {"native", "sync", "desktop", "sync_web"})

    def test_native(self):
        self.assertEqual(scope.classify(["apps/desktop/src-tauri/src/lib.rs"]), {"native", "desktop"})

    def test_android_is_not_a_packaging_gate(self):
        self.assertEqual(scope.classify(["apps/desktop/src-tauri/gen/android/app/src/main/AndroidManifest.xml"]), {"native", "desktop", "deploy_review"})

    def test_web(self):
        self.assertEqual(scope.classify(["web/build.mjs"]), {"site"})

    def test_ci_and_unknown_conservative(self):
        self.assertTrue(scope.RUST | scope.WEB <= scope.classify([".github/workflows/rust-check.yml"]))
        self.assertTrue("unknown" in scope.classify(["new-package/src/lib.rs"]))

    def test_paths_union(self):
        self.assertEqual(scope.classify(["web/build.mjs", "apps/sync-web/src/api.ts"]), {"site", "sync_web"})

    def test_nonhermetic(self):
        self.assertEqual(scope.classify(["integrations/dsh-todo-bridge/src/index.ts"]), {"bridge"})
        self.assertEqual(scope.classify(["apps/sponsor-api/src/server.mjs"]), {"sponsor"})

    def test_shared_manifest(self):
        self.assertTrue(scope.WEB <= scope.classify(["pnpm-lock.yaml"]))
        self.assertIn("sponsor_syntax", scope.classify(["pnpm-lock.yaml"]))

    def test_credentialless_utils(self):
        self.assertEqual(scope.classify(["deploy/imgproxy/imgproxy.py"]), {"imgproxy"})
        self.assertEqual(scope.classify(["deploy/virgo-auth/internal/token/token.go"]), {"auth", "imgproxy"})

    def test_output_complete_and_consistent(self):
        for flags, full in [(set(), False), (scope.RUST, True), ({"bridge"}, False), ({"sponsor"}, False)]:
            valid = "\n".join(f"{k}={v}" for k, v in scope.outputs(flags, full_rust=full).items())
            scope.validate_output(valid, full_rust=full)
            for invalid in ("", valid + "\nunknown_extra=true", valid + "\nnode=false",
                            valid.replace("rust_args=", "rust_args=--workspace ", 1),
                            valid.replace("core=false", "core=invalid", 1) if "core=false" in valid else valid.replace("core=true", "core=invalid", 1)):
                with self.assertRaises(ValueError):
                    scope.validate_output(invalid, full_rust=full)

    def test_bridge_and_sponsor_no_dependency_install(self):
        for flag in ("bridge", "sponsor"):
            self.assertEqual(scope.outputs({flag})["node"], "true")
            self.assertEqual(scope.outputs({flag})["pnpm"], "false")

    def test_release_script_review(self):
        self.assertIn("deploy_review", scope.classify(["scripts/build-android.sh"]))

if __name__ == "__main__":
    unittest.main()
