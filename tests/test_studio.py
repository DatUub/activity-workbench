"""Unit tests and Power-of-10 static checks for Benchmark Studio."""
import ast
import hashlib
import io
import json
import subprocess
import sys
import tempfile
import zipfile
import unittest
import warnings
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import bench_core as core


def import_bundled_kit(temp_root):
    with mock.patch.object(core, "DATA", temp_root):
        with warnings.catch_warnings():
            warnings.filterwarnings("ignore", message=".*is_reserved.*", category=DeprecationWarning)
            return core.import_kit(core.BUNDLE, "Bundled")


class FakeResponse:
    def __init__(self, payload_bytes):
        self._stream = io.BytesIO(payload_bytes)

    def read(self, amt=-1):
        return self._stream.read(amt)

    def __enter__(self):
        return self

    def __exit__(self, *_exc):
        return False


class StudioTests(unittest.TestCase):
    def test_is_activity_review_url(self):
        self.assertTrue(core.is_activity_review_url("https://activity.wtf/review"))
        self.assertTrue(core.is_activity_review_url("https://activity.wtf/review/"))
        self.assertTrue(core.is_activity_review_url("http://activity.wtf/review"))
        self.assertTrue(core.is_activity_review_url("activity.wtf/review"))
        self.assertFalse(core.is_activity_review_url("https://activity.wtf/builds"))
        self.assertFalse(core.is_activity_review_url("https://github.com/user/repo"))
        self.assertFalse(core.is_activity_review_url(""))

    def test_fetch_activity_review_parses_and_filters_unsafe(self):
        sample = {
            "syncedAt": "2026-12-13T01:44:15Z",
            "repos": [
                {"owner": "good-owner", "repo": "good.repo_1", "position": 1, "openedAt": "2026-12-10T01:00:00Z"},
                {"owner": "../evil", "repo": "repo", "position": 2},
                {"owner": "owner", "repo": "..", "position": 3},
                {"owner": "owner/sub", "repo": "repo", "position": 4},
            ],
        }
        raw = json.dumps(sample).encode("utf-8")
        with mock.patch("urllib.request.urlopen", return_value=FakeResponse(raw)):
            result = core.fetch_activity_review()
        self.assertEqual(result["synced_at"], "2026-12-13T01:44:15Z")
        self.assertEqual(len(result["repos"]), 1)
        self.assertEqual(result["repos"][0]["name"], "good-owner/good.repo_1")
        self.assertEqual(result["repos"][0]["url"], "https://github.com/good-owner/good.repo_1")

    def test_fetch_activity_review_rejects_oversized_payload(self):
        oversized = b"x" * (core.MAX_REVIEW_BYTES + 10)
        with mock.patch("urllib.request.urlopen", return_value=FakeResponse(oversized)):
            with self.assertRaisesRegex(RuntimeError, "size limit"):
                core.fetch_activity_review()

    def test_activity_sha_manifest_from_bundled_zip(self):
        with tempfile.TemporaryDirectory() as tmp:
            project = import_bundled_kit(Path(tmp))
            manifest = core.activity_sha_manifest(Path(project["root"]))
            self.assertEqual(len(manifest["runtime_files"]), 13)
            self.assertEqual(len(manifest["archives"]), 3)
            self.assertEqual(len(manifest["presentmon"]), 64)
            self.assertIn("SDL3.dll", manifest["runtime_files"])

    def test_add_catalog_source_and_sha_pinning(self):
        with tempfile.TemporaryDirectory() as tmp:
            project = import_bundled_kit(Path(tmp))
            valid_sha = "a" * 64
            with self.assertRaises(ValueError):
                core.add_catalog_source(project, "https://activity.wtf/review")
            with self.assertRaises(ValueError):
                core.add_catalog_source(project, "https://github.com/test/demo", expected_sha="badsha")
            slug = core.add_catalog_source(
                project, "https://github.com/test-org/demo-build", ref="v1.2.3",
                display_name="Demo Build", expected_sha=valid_sha,
            )
            self.assertEqual(project["expected_sha256"][f"build:{slug}"], valid_sha.upper())
            again = core.add_catalog_source(project, "https://github.com/test-org/demo-build.git", ref="v1.2.3")
            self.assertEqual(slug, again)

    def test_file_sha256_record_and_verify_project_shas(self):
        with tempfile.TemporaryDirectory() as tmp:
            temp_root = Path(tmp)
            project = import_bundled_kit(temp_root)
            kit_root = Path(project["root"])
            work = temp_root / "work"
            work.mkdir()
            project["build_dir"] = str(work)

            # Set up PresentMon and one runtime DLL matching official manifest hashes
            manifest = core.activity_sha_manifest(kit_root)
            tools = kit_root / "tools"
            tools.mkdir(exist_ok=True)
            pm = tools / "PresentMon.exe"
            pm.write_bytes(b"fake-presentmon")
            pm_sha = hashlib.sha256(b"fake-presentmon").hexdigest().upper()
            project.setdefault("expected_sha256", {})["presentmon"] = pm_sha

            # Add an installed build and verify record_build_sha + tampering detection
            slug = core.add_catalog_source(project, "https://github.com/test-org/sample-port", ref="v1.0")
            run_dir = work / f"{slug}-run"
            run_dir.mkdir(parents=True)
            exe = run_dir / "sample.exe"
            exe.write_bytes(b"compiled-binary-v1")
            exe_sha = hashlib.sha256(b"compiled-binary-v1").hexdigest().upper()

            build_info_dir = work / "build-info"
            build_info_dir.mkdir(parents=True)
            core.write_json(build_info_dir / f"{slug}.json", {
                "name": slug, "ready": True, "runExe": "sample.exe", "commit": "1" * 40,
            })
            # Mismatch expected SHA raises
            with self.assertRaisesRegex(RuntimeError, "SHA-256 mismatch"):
                core.record_build_sha(work, slug, "f" * 64)
            recorded = core.record_build_sha(work, slug, exe_sha)
            self.assertEqual(recorded, exe_sha)

            # Game executable unpinned -> unpinned status
            game_exe = temp_root / "game.exe"
            game_exe.write_bytes(b"game-data")
            project["game"] = str(game_exe)

            checks = core.verify_project_shas(project, slugs=[slug])
            by_key = {item["key"]: item for item in checks}
            self.assertEqual(by_key["presentmon"]["status"], "verified")
            self.assertEqual(by_key[f"build:{slug}"]["status"], "verified")
            self.assertEqual(by_key["game"]["status"], "unpinned")
            self.assertEqual(by_key["runtime:SDL3.dll"]["status"], "missing")

            # Tamper with build exe (without pinned expected_sha256 -> "modified")
            exe.write_bytes(b"tampered-binary")
            checks_after = core.verify_project_shas(project, slugs=[slug])
            by_key_after = {item["key"]: item for item in checks_after}
            self.assertEqual(by_key_after[f"build:{slug}"]["status"], "modified")

            # Tamper with PresentMon (with pinned expected_sha256 -> "mismatch")
            pm.write_bytes(b"tampered-pm")
            checks_pm = core.verify_project_shas(project, slugs=[slug])
            by_key_pm = {item["key"]: item for item in checks_pm}
            self.assertEqual(by_key_pm["presentmon"]["status"], "mismatch")

            # Check copied runtime DLL tampering detection inside build run dir
            sdl_copy = run_dir / "SDL3.dll"
            sdl_copy.write_bytes(b"wrong-sdl")
            checks_dll = core.verify_project_shas(project, slugs=[slug])
            by_key_dll = {item["key"]: item for item in checks_dll}
            self.assertEqual(by_key_dll[f"build_dll:{slug}:SDL3.dll"]["status"], "mismatch")

            # Check VirusTotal URL helper
            self.assertEqual(
                core.virustotal_hash_url(exe_sha),
                f"https://www.virustotal.com/gui/file/{exe_sha.lower()}",
            )
            self.assertEqual(manifest["presentmon"], manifest["presentmon"].upper())

    def test_scan_malware_defender_states(self):
        with tempfile.TemporaryDirectory() as tmp:
            sample = Path(tmp) / "test.exe"
            sample.write_bytes(b"MZ")
            fake_def = Path(tmp) / "MpCmdRun.exe"

            with mock.patch.object(core, "find_defender", return_value=None):
                res = core.scan_malware_defender(sample)
                self.assertEqual(res["status"], "unavailable")

            with mock.patch.object(core, "find_defender", return_value=fake_def):
                missing_res = core.scan_malware_defender(Path(tmp) / "nope.exe")
                self.assertEqual(missing_res["status"], "error")

                clean_proc = subprocess.CompletedProcess([], 0, stdout="Scan finished.\nfound no threats.", stderr="")
                with mock.patch("subprocess.run", return_value=clean_proc):
                    self.assertEqual(core.scan_malware_defender(sample)["status"], "clean")

                threat_proc = subprocess.CompletedProcess([], 2, stdout="CmdTool: found 1 threat(s)", stderr="")
                with mock.patch("subprocess.run", return_value=threat_proc):
                    self.assertEqual(core.scan_malware_defender(sample)["status"], "threat")

                err_proc = subprocess.CompletedProcess([], 2, stdout="Access denied", stderr="")
                with mock.patch("subprocess.run", return_value=err_proc):
                    self.assertEqual(core.scan_malware_defender(sample)["status"], "error")

    def test_p10_static_compliance_on_new_functions(self):
        core_targets = {
            "is_activity_review_url", "fetch_activity_review", "normalize_sha256",
            "file_sha256", "virustotal_hash_url", "activity_sha_manifest",
            "add_catalog_source", "add_source", "build_executable",
            "record_build_sha", "_sha_record", "_check_file_sha",
            "_check_presentmon_shas", "_check_runtime_shas", "_check_git_commit_sha",
            "_check_build_runtime_dlls", "_check_build_shas", "verify_project_shas",
            "find_defender", "_classify_defender_result", "scan_malware_defender",
        }
        core_tree = ast.parse(core.read_text(ROOT / "bench_core.py"))
        checked = set()
        for node in ast.walk(core_tree):
            if isinstance(node, ast.FunctionDef) and node.name in core_targets:
                checked.add(node.name)
                lines = (node.end_lineno or node.lineno) - node.lineno + 1
                self.assertLessEqual(lines, 60, f"bench_core.{node.name} has {lines} lines (>60)")
                for sub in ast.walk(node):
                    self.assertNotIsInstance(sub, ast.While, f"Unbounded while loop in bench_core.{node.name}")
                    if isinstance(sub, ast.Call) and isinstance(sub.func, ast.Name):
                        self.assertNotEqual(sub.func.id, node.name, f"Recursion in bench_core.{node.name}")
        self.assertEqual(checked, core_targets)

        desk_tree = ast.parse(core.read_text(ROOT / "benchdesk.py"))
        desk_checked = []
        for node in ast.walk(desk_tree):
            if isinstance(node, ast.ClassDef) and node.name in ("AddSourceDialog", "IntegrityDialog"):
                for item in node.body:
                    if isinstance(item, ast.FunctionDef):
                        desk_checked.append(f"{node.name}.{item.name}")
                        lines = (item.end_lineno or item.lineno) - item.lineno + 1
                        self.assertLessEqual(lines, 60, f"{node.name}.{item.name} has {lines} lines (>60)")
                        for sub in ast.walk(item):
                            self.assertNotIsInstance(sub, ast.While, f"Unbounded while loop in {node.name}.{item.name}")
            elif isinstance(node, ast.FunctionDef) and node.name == "confirm_run_integrity":
                desk_checked.append("Studio.confirm_run_integrity")
                lines = (node.end_lineno or node.lineno) - node.lineno + 1
                self.assertLessEqual(lines, 60)
        self.assertIn("Studio.confirm_run_integrity", desk_checked)
        self.assertGreaterEqual(len(desk_checked), 18)

    def test_app_updater_semver_and_sha_parsing(self):
        self.assertEqual(core.parse_semver("0.1.1"), (0, 1, 1, 0))
        self.assertEqual(core.parse_semver("v0.1.2"), (0, 1, 2, 0))
        self.assertLess(core.parse_semver("0.1.1"), core.parse_semver("v0.1.2"))
        self.assertIsNone(core.parse_semver("not-a-version"))

        sha = "a" * 64
        parsed = core.parse_sha256sums(f"{sha}  Benchmark-Studio-0.1.2-win-x64.exe\n")
        self.assertEqual(parsed["Benchmark-Studio-0.1.2-win-x64.exe"], sha)

    def test_app_updater_check_download_and_verify(self):
        payload = b"fake-binary-payload-for-test"
        expected_sha = hashlib.sha256(payload).hexdigest()
        asset = core._platform_release_asset("0.9.9")
        sums_body = f"{expected_sha}  {asset}\n".encode("utf-8")

        class FakeResp:
            def __init__(self, url, data=b""):
                self._url = url
                self._data = data
                self._pos = 0
                self.headers = {"Content-Length": str(len(data))}

            def geturl(self):
                return self._url

            def read(self, n=-1):
                if n < 0:
                    chunk, self._pos = self._data[self._pos:], len(self._data)
                    return chunk
                chunk = self._data[self._pos:self._pos + n]
                self._pos += len(chunk)
                return chunk

            def __enter__(self):
                return self

            def __exit__(self, *args):
                return False

        def fake_urlopen(req, timeout=12):
            url = req.full_url if hasattr(req, "full_url") else str(req)
            if url.endswith("/releases/latest"):
                return FakeResp("https://github.com/ScikuVRC/luna-benchmark-studio/releases/tag/v0.9.9")
            if url.endswith("/SHA256SUMS.txt"):
                return FakeResp(url, sums_body)
            return FakeResp(url, payload)

        with tempfile.TemporaryDirectory() as tmp:
            with mock.patch("urllib.request.urlopen", side_effect=fake_urlopen):
                info = core.check_app_update(current_version="0.1.1")
                self.assertIsNotNone(info)
                self.assertEqual(info["version"], "0.9.9")
                self.assertEqual(info["sha256"], expected_sha)
                # Same version with matching SHA -> up to date
                self.assertIsNone(core.check_app_update(current_version="0.9.9", local_sha=expected_sha))
                # Same version with different SHA -> detects hotfix push!
                hotfix = core.check_app_update(current_version="0.9.9", local_sha="1" * 64)
                self.assertIsNotNone(hotfix)
                self.assertTrue(hotfix["hotfix"])
                self.assertIn("new fix", hotfix["version"])

                downloaded = core.download_app_update(info, dest_dir=Path(tmp))
                self.assertEqual(downloaded.read_bytes(), payload)

                bad_info = {**info, "sha256": "0" * 64}
                downloaded.unlink()
                with self.assertRaises(RuntimeError):
                    core.download_app_update(bad_info, dest_dir=Path(tmp))

    def test_release_link_normalizes_github_subpaths(self):
        self.assertEqual(
            core.source_revision("https://github.com/motherforge/mothercore/releases", "v0.2.3"),
            ("https://github.com/motherforge/mothercore", "v0.2.3"),
        )
        self.assertEqual(
            core.source_revision("https://github.com/motherforge/mothercore/releases/latest", ""),
            ("https://github.com/motherforge/mothercore", ""),
        )
        self.assertEqual(
            core.source_revision("https://github.com/motherforge/mothercore/releases/tag/v0.2.3", ""),
            ("https://github.com/motherforge/mothercore", "v0.2.3"),
        )
        self.assertEqual(
            core.source_revision("https://github.com/motherforge/mothercore/tree/main", ""),
            ("https://github.com/motherforge/mothercore", "main"),
        )

    def test_start_activity_quotes_spaced_path_for_elevated_start_process(self):
        with tempfile.TemporaryDirectory(prefix="Benchmark Studio ") as tmp:
            root = Path(tmp)
            with mock.patch("subprocess.Popen") as popen_mock:
                core.start_activity(root, "", "mothercore", elevated=True, fresh=False)
                popen_mock.assert_called_once()
                cmd = popen_mock.call_args[0][0]
                broker = cmd[-1]
                launcher = root / "scripts" / ".luna-run.ps1"
                self.assertIn(f"'\"{launcher}\"'", broker)

    def test_activity_pass_repair_quotes_nested_launcher_and_reports_failure(self):
        with tempfile.TemporaryDirectory(prefix="Benchmark Studio ") as tmp:
            root = Path(tmp)
            scripts = root / "scripts"
            scripts.mkdir()
            path = scripts / "bench.ps1"
            with zipfile.ZipFile(core.BUNDLE) as bundle:
                path.write_bytes(bundle.read("activity-bench-kit/scripts/bench.ps1"))
            core.repair_activity_pass_launcher(root)
            fixed = core.read_text(path)
            self.assertIn(r"""'-File', "`"$Play`"" """.rstrip(), fixed)
            self.assertIn("$launcher.HasExited -and $launcher.ExitCode -ne 0", fixed)
            self.assertIn("Get-Content -LiteralPath $launchError -Tail 6", fixed)
            core.repair_activity_pass_launcher(root)
            self.assertEqual(core.read_text(path), fixed)

    def test_windows_updater_script_is_plain_cmd(self):
        with tempfile.TemporaryDirectory() as tmp:
            script = core._write_windows_updater(Path(tmp) / "new.exe", Path(tmp) / "app.exe", 12345)
            try:
                content = script.read_text(encoding="ascii")
                self.assertIn('set "PID=12345"', content)
                self.assertNotIn("EncodedCommand", content)
                self.assertNotIn("FromBase64String", content)
            finally:
                script.unlink(missing_ok=True)


if __name__ == "__main__":
    unittest.main()
