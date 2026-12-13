"""Local project, kit and result handling for Benchmark Studio."""
from __future__ import annotations

import base64
import csv
import io
import json
import math
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import uuid
import zipfile
from contextlib import contextmanager
from datetime import datetime
from pathlib import Path, PurePosixPath
from urllib.parse import unquote, urlsplit

APP = Path(__file__).resolve().parent
BUNDLE = APP / "assets" / "activity-bench-kit.zip"
DATA = Path(os.environ.get("BENCHMARK_STUDIO_HOME") or
            (Path(os.environ.get("LOCALAPPDATA", Path.home())) / "Benchmark Studio"))
CREATE_CONSOLE = getattr(subprocess, "CREATE_NEW_CONSOLE", 0)
HIDDEN = getattr(subprocess, "CREATE_NO_WINDOW", 0)
POWERSHELL = str(Path(os.environ.get("SystemRoot", r"C:\Windows")) /
                 r"System32\WindowsPowerShell\v1.0\powershell.exe")
METRICS = {
    "Frame capture average FPS": ("capture", "FPS"),
    "Game-reported average FPS": ("game", "FPS"),
    "99th-percentile frame time": ("p99", "ms"),
    "Process memory peak": ("ram", "MiB"),
}


def read_text(path):
    raw = Path(path).read_bytes()
    if raw.startswith((b"\xff\xfe", b"\xfe\xff")):
        return raw.decode("utf-16")
    return raw.decode("utf-8-sig")


def read_json(path, default=None):
    try:
        return json.loads(read_text(path))
    except FileNotFoundError:
        return default


def atomic_text(path, text, encoding="utf-8"):
    path = Path(path)
    with tempfile.NamedTemporaryFile("w", encoding=encoding, newline="", delete=False,
                                     dir=path.parent) as stream:
        stream.write(text)
        temporary = Path(stream.name)
    try:
        temporary.replace(path)
    finally:
        temporary.unlink(missing_ok=True)


def write_json(path, data):
    atomic_text(path, json.dumps(data, indent=2, ensure_ascii=False) + "\n")


def import_kit(source, name):
    source = Path(source).resolve()
    store = DATA / "kits"
    store.mkdir(parents=True, exist_ok=True)
    target = store / uuid.uuid4().hex
    with tempfile.TemporaryDirectory(dir=store) as temp:
        extracted = Path(temp) / "payload"
        if source.is_dir():
            candidates = [source]
            if not any((source / marker).is_file() for marker in ("Start-Bench.ps1", "benchkit.json")):
                candidates.extend(p for p in source.iterdir() if p.is_dir())
            kit, mode = locate_kit(candidates)
            if kit == DATA or DATA.is_relative_to(kit):
                raise ValueError("Pick the kit folder itself.")
            shutil.copytree(kit, extracted)
            kit = extracted
        elif source.name.lower() == "benchkit.json":
            kit, mode = locate_kit([source.parent])
            if DATA.is_relative_to(kit):
                raise ValueError("Pick a dedicated folder for the kit.")
            shutil.copytree(kit, extracted)
            kit = extracted
        else:
            extracted.mkdir()
            with zipfile.ZipFile(source) as archive:
                for entry in archive.infolist():
                    path = PurePosixPath(entry.filename.replace("\\", "/"))
                    if (not path.parts or path.is_absolute() or ".." in path.parts
                            or any(re.search(r'[:<>"|?*]', part) or part.rstrip(" .") != part
                                   or Path(part.split(".")[0]).is_reserved() for part in path.parts)
                            or stat.S_ISLNK(entry.external_attr >> 16)):
                        raise ValueError("The ZIP contains an unsupported path.")
                    output = extracted.joinpath(*path.parts)
                    if not output.resolve().is_relative_to(extracted.resolve()):
                        raise ValueError("The ZIP contains an unsupported path.")
                    if entry.is_dir():
                        output.mkdir(parents=True, exist_ok=True)
                    else:
                        output.parent.mkdir(parents=True, exist_ok=True)
                        with archive.open(entry) as data, output.open("wb") as destination:
                            shutil.copyfileobj(data, destination)
            kit, mode = locate_kit([extracted, *(p for p in extracted.iterdir() if p.is_dir())])
        shutil.move(str(kit), str(target))
    return {"name": name, "root": str(target), "mode": mode, "build_dir": "",
            "game": "", "presentmon": "", "source": "", "ref": "", "code": "",
            "only": "", "catalog_builds": [], "imports": []}


def locate_kit(candidates):
    for kit in candidates:
        if (kit / "benchkit.json").is_file():
            manifest = read_json(kit / "benchkit.json")
            if not isinstance(manifest, dict) or manifest.get("version") != 1:
                raise ValueError("benchkit.json must be a JSON object with version 1.")
            return kit, "custom"
        if all((kit / item).is_file() for item in (
                "Start-Bench.ps1", "scripts/setup.ps1", "config.ps1", "builds/catalog.txt", "queue.txt")):
            return kit, "activity"
    raise ValueError("No actiVIty kit or benchkit.json was found at the top of the import.")


def initial_state():
    DATA.mkdir(parents=True, exist_ok=True)
    path = DATA / "projects.json"
    stored = read_json(path)
    if stored is not None:
        return stored
    example = import_kit(BUNDLE, "actiVIty FAIRkit")
    state = {"active": 0, "projects": [example]}
    write_json(path, state)
    return state


def catalog(root):
    return [row.strip().split("|") for row in read_text(root / "builds" / "catalog.txt").splitlines()
            if row.strip() and not row.lstrip().startswith("#") and len(row.split("|")) == 6]


def queue(root):
    return [row.split("|")[0].strip() for row in read_text(root / "queue.txt").splitlines()
            if row.strip() and not row.lstrip().startswith("#") and len(row.split("|")) >= 6]


def validate_paths(project, game_required=True, check_game=True):
    work = Path(project["build_dir"])
    if not work.is_absolute():
        raise ValueError("Pick an absolute build folder.")
    if not check_game:
        return work
    if project["game"]:
        game = Path(project["game"])
        if not game.is_absolute() or not game.is_file() or game.suffix.lower() != ".exe":
            raise ValueError("Pick an existing game .exe.")
    elif game_required:
        raise ValueError("Pick the game executable.")
    return work


def source_revision(source, ref):
    source, ref = source.strip().rstrip("/"), ref.strip()
    if ref.startswith("https://"):
        repo, tag = release_link(ref)
        if not tag:
            raise ValueError("Use a tag, a commit, or a GitHub release link for the revision.")
        if source:
            given_repo, _ = release_link(source)
            if repo.removesuffix(".git").casefold() != given_repo.removesuffix(".git").casefold():
                raise ValueError("The release link belongs to a different repository.")
        return repo, tag
    repo, tag = release_link(source)
    return repo, ref or tag


def release_link(source):
    parsed = urlsplit(source)
    match = re.fullmatch(r"/([^/]+)/([^/]+)/releases/tag/(.+)", parsed.path)
    if parsed.netloc.lower() == "github.com" and parsed.scheme == "https" and match:
        owner, repo, tag = match.groups()
        return f"https://github.com/{owner}/{repo}", unquote(tag)
    return source, ""


def add_source(project):
    root = Path(project["root"])
    source, ref = source_revision(project["source"], project["ref"])
    parsed = urlsplit(source)
    if (parsed.scheme != "https" or not parsed.hostname or not parsed.path.strip("/")
            or parsed.username or re.search(r"[|\s]", source)
            or re.search(r"[|\s]", ref) or ref.startswith("-") or "://" in ref):
        raise ValueError("Enter an HTTPS Git URL and an optional tag or commit.")
    project.update(source=source, ref=ref)
    rows = catalog(root)
    for name, _, url, version, *_ in rows:
        if url.rstrip("/").removesuffix(".git") == source.removesuffix(".git") and version == ref:
            return name
    label = parsed.path.rsplit("/", 1)[-1].removesuffix(".git")
    base = re.sub(r"[^a-z0-9-]+", "-", label.lower()).strip("-")[:55] or "build"
    used = {row[0].lower() for row in rows}
    name = base
    while name in used or (root / "builds" / name).exists():
        name = f"{base}-{uuid.uuid4().hex[:6]}"
    file = root / "builds" / "catalog.txt"
    atomic_text(file, read_text(file).rstrip("\r\n") + f"\n{name}|{label}|{source}|{ref}|?|auto\n")
    return name


def repair_release_revisions(root, selected):
    path = root / "builds" / "catalog.txt"
    raw = read_text(path)
    lines = raw.splitlines(keepends=True)
    for index, line in enumerate(lines):
        if line.lstrip().startswith("#"):
            continue
        row = line.rstrip("\r\n").split("|")
        if len(row) != 6 or row[0].strip() not in selected:
            continue
        source, ref = source_revision(row[2], row[3])
        if (source, ref) != (row[2].strip(), row[3].strip()):
            row[2:4] = source, ref
            lines[index] = "|".join(row) + line[len(line.rstrip("\r\n")):]
    repaired = "".join(lines)
    if repaired != raw:
        atomic_text(path, repaired)


def configure_activity(project, game_required=True):
    work = validate_paths(project, game_required, check_game=game_required)
    if not work.drive or work.drive.startswith("\\\\"):
        raise ValueError("actiVIty Setup requires a local drive letter for its build folder.")
    root = Path(project["root"])
    pm = project["presentmon"]
    if pm and (not Path(pm).is_absolute() or not Path(pm).is_file()):
        raise ValueError("Pick an existing PresentMon executable.")
    config = root / "config.ps1"
    updated = read_text(config)
    for key, value in {"GameExe": project["game"], "BuildsDir": str(work), "BenchPresentMon": pm}.items():
        # Base64 keeps every path literal in PowerShell, including Unicode and apostrophes.
        encoded = base64.b64encode(value.encode("utf-8")).decode("ascii")
        assignment = f"${key} = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}'))"
        updated, count = re.subn(rf"(?m)^\${key}\s*=.*$", lambda _: assignment, updated, count=1)
        if not count:
            raise ValueError(f"config.ps1 is missing the {key} assignment.")
    atomic_text(config, updated, "utf-8-sig")
    return root, work


def installed_build(work, slug):
    if not work or not re.fullmatch(r"[a-z0-9][a-z0-9-]*", slug):
        return None
    try:
        info = read_json(work / "build-info" / f"{slug}.json", {})
    except (OSError, ValueError):
        return None
    if not isinstance(info, dict) or not info.get("ready"):
        return None
    program = (work / f"{slug}-run" / info["runExe"] if info.get("runExe") else
               work / f"{slug}-src" / str(info.get("exe", "")))
    return info if program.is_file() else None


def managed_build_paths(root, work, row):
    slug = row[0]
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", slug) or Path(slug).is_reserved():
        raise ValueError("This catalog entry has an unsupported build ID.")
    paths = [(work, Path(f"{slug}-src")), (work, Path(f"{slug}-run")),
             (work, Path("build-info") / f"{slug}.json")]
    if row[-1] == "auto":
        paths.extend((root, Path("builds") / slug / script) for script in ("play.ps1", "prep.ps1"))
    for base, relative in paths:
        base = base.resolve()
        path = base / relative
        if path.resolve() != path:
            raise ValueError(f"The managed build path is redirected: {path}")
        yield path


def remove_path(path):
    if path.is_dir() and not path.is_symlink():
        def clear_readonly(operation, name, _error):
            if Path(name).is_symlink():
                raise OSError(f"Unable to remove {name}")
            os.chmod(name, stat.S_IWRITE)
            operation(name)
        shutil.rmtree(path, onerror=clear_readonly)
    else:
        path.unlink(missing_ok=True)


@contextmanager
def replace_build_files(paths, *, keep_new):
    """Park each managed path on its own volume so a failed update can restore it."""
    token = uuid.uuid4().hex[:8]
    moved = {}
    started = False
    try:
        for path in paths:
            if path.exists():
                backup = path.with_name(f".luna-{token}-{path.name}")
                path.rename(backup)
                moved[path] = backup
        started = True
        yield
    except BaseException:
        failed = []
        if started and keep_new:
            for path in paths:
                if path.exists():
                    failed.append(path.rename(path.with_name(f".luna-{token}-failed-{path.name}")))
        for path, backup in moved.items():
            backup.rename(path)
        for path in failed:
            remove_path(path)
        raise
    else:
        for backup in moved.values():
            remove_path(backup)


def write_queue_entry(root, slug, new_line=""):
    path = root / "queue.txt"
    lines = read_text(path).splitlines()
    original = next((index for index, line in enumerate(lines) if line.split("|")[0].strip() == slug), len(lines))
    if new_line and original < len(lines):
        fields, prior = new_line.split("|"), lines[original].split("|")
        if len(fields) >= 6 and len(prior) >= 6:
            fields[4:6] = prior[4:6]
            new_line = "|".join(fields)
    lines = [line for line in lines if line.split("|")[0].strip() != slug]
    if new_line:
        lines.insert(original, new_line)
    atomic_text(path, "\n".join(lines) + "\n")


def studio_setup_script(source):
    # Reuse the kit's tooling, downloads and launchers while taking selections and output from Studio.
    selection = r"""
# Selection supplied by Benchmark Studio
$chosen = @(Read-Catalog | Where-Object { $_.Name -eq $env:LUNA_BUILD_ID })
if ($chosen.Count -ne 1) { Fail 'The selected catalog build could not be resolved.' }
if ($env:LUNA_BUILD_REF) { $chosen[0].Version = $env:LUNA_BUILD_REF }

"""
    source, count = re.subn(r"(?ms)^# 5\. Pick the builds\b.*?(?=^# 6\. Runtime files\b)",
                            lambda _: selection, source, count=1)
    source, game_step = re.subn(r"(?ms)^# 2\. The game\b.*?(?=^# 3\. Work folder\b)", "", source, count=1)
    target = "Set-Content (Join-Path $Kit 'queue.txt')"
    prompt = "function Read-Line([string]$p)"
    if count != 1 or game_step != 1 or source.count(target) != 1 or source.count(prompt) != 1:
        raise ValueError("This actiVIty setup script does not support Studio's download controls.")
    source = source.replace(target, "Set-Content -LiteralPath $env:LUNA_BUILD_QUEUE")
    source = re.sub(r"(?m)^function Read-Line\([^\n]*\n",
                    lambda _: 'function Read-Line([string]$p) { throw "Setup needs attention: $p. Review the prerequisite above and retry." }\n',
                    source, count=1)
    # The original banner's next steps apply to its interactive menu.
    source = source.split("Write-Host '  Next:'", 1)[0]
    return "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n" + source


def install_activity_build(project, row, revision, log):
    slug = row[0]
    root, work = configure_activity(project, game_required=False)
    paths = list(managed_build_paths(root, work, row))
    repair_release_revisions(root, [slug])
    work.mkdir(parents=True, exist_ok=True)
    scaffold = root / "scripts" / f".luna-setup-{uuid.uuid4().hex}.ps1"
    setup = studio_setup_script(read_text(root / "scripts" / "setup.ps1"))
    with tempfile.TemporaryDirectory(prefix="luna-build-") as temporary:
        entry_file = Path(temporary) / "queue.txt"
        try:
            atomic_text(scaffold, setup, "utf-8-sig")
            updating = bool(revision and installed_build(work, slug))

            def install():
                run_logged([POWERSHELL, "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                            "-File", str(scaffold)], root,
                           {"LUNA_BUILD_ID": slug, "LUNA_BUILD_REF": revision,
                            "LUNA_BUILD_QUEUE": str(entry_file), "GIT_TERMINAL_PROMPT": "0",
                            "GCM_INTERACTIVE": "never"}, log)
                rows = read_text(entry_file).splitlines()
                entry = next((line for line in rows if line.startswith(slug + "|")), "")
                if not entry or not installed_build(work, slug):
                    raise RuntimeError("Setup ended before the build was ready. See the build log.")
                write_queue_entry(root, slug, entry)

            if updating:
                with replace_build_files(paths, keep_new=True):
                    install()
            else:
                install()
        finally:
            scaffold.unlink(missing_ok=True)


def delete_activity_build(project, row):
    root = Path(project["root"])
    work = validate_paths(project, game_required=False, check_game=False)
    slug = row[0]
    paths = list(managed_build_paths(root, work, row))
    if not (installed_build(work, slug) or (work / f"{slug}-src" / ".git").is_dir()):
        raise ValueError("There is no managed download to delete for this build.")
    with replace_build_files(paths, keep_new=False):
        write_queue_entry(root, slug)


def check_build_update(row, info):
    url = row[2]
    parsed = urlsplit(url)
    if parsed.scheme != "https" or not parsed.hostname or parsed.username:
        return None
    git = shutil.which("git")
    if not git:
        raise RuntimeError("Git is needed to check for build updates.")
    result = subprocess.run([git, "ls-remote", "--symref", "--", url], timeout=14, check=True,
                            env={**os.environ, "GIT_TERMINAL_PROMPT": "0", "GCM_INTERACTIVE": "never"},
                            capture_output=True, text=True, creationflags=HIDDEN)
    refs = {ref: sha for line in result.stdout.splitlines() if "\t" in line
            for sha, ref in [line.split("\t", 1)] if re.fullmatch("[0-9a-f]{40,64}", sha)}
    current, commit = str(info.get("version") or "HEAD"), info.get("commit")
    if not commit:
        return None
    tag = f"refs/tags/{current}"
    current_ref = tag if tag in refs else current

    def version(name):
        match = re.fullmatch(r"v?(\d+(?:\.\d+){0,3})(?:-([0-9a-zA-Z.-]+))?", name)
        if not match:
            return None
        parts = tuple(map(int, match[1].split(".")))
        suffix = tuple((0, int(token)) if token.isdecimal() else (1, token.lower())
                       for token in (match[2] or "").split("."))
        return (parts + (0,) * (4 - len(parts)), match[2] is None, suffix)

    baseline = version(current) if current_ref == tag else None
    if baseline:
        candidates = []
        for ref in refs:
            if ref.startswith("refs/tags/") and not ref.endswith("^{}"):
                name = ref.removeprefix("refs/tags/")
                candidate = version(name)
                if candidate and candidate > baseline and (not baseline[1] or candidate[1]):
                    candidates.append((candidate, name, refs.get(ref + "^{}", refs[ref])))
        if candidates:
            _, name, head = max(candidates)
            return name if head != commit else None
    if not current_ref.startswith("refs/") and current_ref != "HEAD":
        current_ref = f"refs/heads/{current_ref}"
    head = refs.get(current_ref + "^{}", refs.get(current_ref))
    return current if head and head != commit else None


def prepare_activity_run(project, fresh):
    root, work = configure_activity(project)
    names = queue(root)
    only = project["only"]
    if not names or (only and only not in names):
        raise ValueError("Build the selected source before running the benchmark.")
    catalog_ids = {row[0] for row in catalog(root)}
    unavailable = [slug for slug in ([only] if only else names)
                   if slug in catalog_ids and not installed_build(work, slug)]
    if unavailable:
        raise ValueError("Download the missing build(s) at the selected destination: " + ", ".join(unavailable))
    code = project["code"].strip().upper()
    info = read_json(root / "results" / "run-info.json", {}) if not fresh else {}
    if info and not code:
        code = info.get("code") or ""
    if info and code != (info.get("code") or ""):
        raise ValueError("Resume with the previous run code or start a fresh run.")
    if code and (not re.fullmatch(r"AV-[A-Z0-9]{4}-[A-Z0-9]{4}", code)
                 or code in {"AV-XXXX-XXXX", "AV-7K3Q-9M2P"}):
        raise ValueError("Enter an actiVIty run code or leave it blank for local testing.")
    return root, code, only


def zip_output_folder(project):
    value = project.get("zip_output", "").strip()
    if not value:
        return None
    folder = Path(value)
    if not folder.is_absolute():
        raise ValueError("Choose an absolute ZIP output folder.")
    folder = folder.resolve()
    if project["mode"] == "activity":
        root = Path(project["root"]).resolve()
        if folder == root / "zips":
            return None
        if any(folder.is_relative_to(root / name) for name in ("results", "zips", "gamelogs", "old-results")):
            raise ValueError("Choose a ZIP output folder outside the kit's benchmark data folders.")
    return folder


def check_zip_output(project):
    folder = zip_output_folder(project)
    if folder:
        folder.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryFile(dir=folder):
            pass
    return folder


def copy_result_zips(files, folder):
    count = 0
    for source in files:
        if not zipfile.is_zipfile(source):
            continue
        folder.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=folder, delete=False) as stream:
            temporary = Path(stream.name)
        try:
            shutil.copyfile(source, temporary)
            temporary.replace(folder / source.name)
        finally:
            temporary.unlink(missing_ok=True)
        count += 1
    return count


def export_activity_zips(project):
    destination = zip_output_folder(project)
    root = Path(project["root"])
    archives = sorted((root / "zips").glob("*.zip"))
    if not destination or not archives:
        return 0
    # Store the name with the session so resumes and manual exports use the same folder.
    results = root / "results"
    results.mkdir(exist_ok=True)
    marker = results / ".luna-zip-export"
    try:
        session = read_text(marker).strip()
    except FileNotFoundError:
        session = ""
    if not re.fullmatch(r"actiVIty-\d{8}-\d{6}-[0-9a-f]{8}", session):
        session = "actiVIty-" + datetime.now().strftime("%Y%m%d-%H%M%S") + "-" + uuid.uuid4().hex[:8]
        atomic_text(marker, session)
    return copy_result_zips(archives, destination / session)


def start_activity(root, code, only, elevated, fresh):
    # Run via an encoded launcher, using literal paths and waiting for the elevated child.
    (root / "STOP").unlink(missing_ok=True)
    payload = json.dumps({"root": str(root), "code": code, "only": only, "fresh": fresh})
    data = base64.b64encode(payload.encode("utf-8")).decode("ascii")
    body = r"""
$ErrorActionPreference = 'Stop'
$d = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('@DATA@')) | ConvertFrom-Json
Set-Location -LiteralPath $d.root
try {
    if ($d.fresh -and (@('results','zips','gamelogs') | Where-Object { Test-Path -LiteralPath $_ })) {
        $archive = Join-Path 'old-results' ((Get-Date -Format 'yyyy-MM-dd_HHmmss') + '-' + [guid]::NewGuid().ToString('N').Substring(0,6))
        New-Item -ItemType Directory -Path $archive -Force | Out-Null
        foreach ($item in 'results','zips','gamelogs') {
            if (Test-Path -LiteralPath $item) { Move-Item -LiteralPath $item -Destination $archive }
        }
    }
    & '.\Start-Bench.ps1' -Code $d.code -Only $d.only
} catch {
    Write-Host $_ -ForegroundColor Red
    Read-Host 'Press Enter to close'
    exit 1
}
""".replace("@DATA@", data)
    encoded = base64.b64encode(body.encode("utf-16-le")).decode("ascii")
    args = ["-NoProfile", "-ExecutionPolicy", "Bypass", "-EncodedCommand", encoded]
    if not elevated:
        return subprocess.Popen([POWERSHELL, *args], cwd=root, creationflags=CREATE_CONSOLE)
    broker = ("try { $p = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') "
              f"-ArgumentList '{' '.join(args)}' -Verb RunAs -Wait -PassThru -ErrorAction Stop; "
              "exit $p.ExitCode } catch { exit 1 }")
    return subprocess.Popen([POWERSHELL, "-NoProfile", "-Command", broker],
                            cwd=root, creationflags=HIDDEN)


def custom_fields(project):
    root = Path(project["root"])
    manifest = read_json(root / "benchkit.json")
    if not isinstance(manifest, dict) or manifest.get("version") != 1:
        raise ValueError("The custom kit requires benchkit.json with version 1.")
    for key in ("build", "run"):
        values = manifest.get(key, {})
        if not isinstance(values, dict):
            raise ValueError(f"{key} must be a JSON object.")
    return root, manifest


def custom_operation(project, runner, operation, log):
    root, manifest = custom_fields(project)
    work = validate_paths(project, game_required=False)
    values = manifest.get(operation, {})
    source = project["source"].strip()
    remote = source.startswith("https://")
    if remote:
        url = urlsplit(source)
        if not url.hostname or url.username or any(c.isspace() for c in source):
            raise ValueError("Enter an HTTPS Git URL without credentials.")
    elif source and not (Path(source).is_absolute() and Path(source).is_dir()):
        raise ValueError("Choose a local source folder or enter an HTTPS Git URL.")
    clone = work / ".benchstudio-source" / root.name
    stage = clone if remote else Path(source or root)
    run_path = work / "benchmark-results" / root.name / (
        datetime.now().strftime("%Y-%m-%d_%H%M%S") + "-" + uuid.uuid4().hex[:6])
    locations = {"source": str(stage), "build": str(work), "game": project["game"],
                 "game_dir": str(Path(project["game"]).parent) if project["game"] else str(work),
                 "kit": str(root), "output": str(run_path)}

    def expand(value):
        return re.sub(r"\{(source|build|game|game_dir|kit|output)\}", lambda m: locations[m[1]], value)

    args = values.get("command", ["{game}"] if operation == "run" else [])
    if not isinstance(args, list) or not all(isinstance(arg, str) for arg in args):
        raise ValueError("Commands must be JSON arrays of strings.")
    args = [expand(arg) for arg in args]
    if not args or not args[0]:
        raise ValueError("Configure a command in benchkit.json or pick the game executable.")
    cwd = Path(expand(values.get("cwd", "{build}")))
    env = values.get("environment", {})
    if not isinstance(env, dict) or not all(isinstance(value, str) for value in env.values()):
        raise ValueError("Environment values must be strings.")
    env = {key: expand(value) for key, value in env.items()}
    work.mkdir(parents=True, exist_ok=True)
    if operation == "build" and remote:
        ref = project["ref"].strip()
        git = ["git", "-C", str(stage)]
        if stage.exists():
            existing = subprocess.check_output([*git, "remote", "get-url", "origin"],
                                               text=True, creationflags=HIDDEN).strip()
            if existing != source:
                raise ValueError(f"The source URL changed. Choose a new build folder or move {stage}.")
            run_logged([*git, "fetch", "origin"], work, {}, log)
        else:
            stage.parent.mkdir(parents=True, exist_ok=True)
            run_logged(["git", "clone", "--", source, str(stage)], work, {}, log)
        if ref:
            revision = subprocess.check_output([*git, "rev-parse", "--verify", "--end-of-options",
                                                ref + "^{commit}"], text=True, creationflags=HIDDEN).strip()
            run_logged([*git, "checkout", "--detach", revision], work, {}, log)
        else:
            run_logged([*git, "checkout", "--detach", "origin/HEAD"], work, {}, log)
    if not cwd.is_dir():
        raise ValueError(f"The command working folder does not exist: {cwd}")
    if operation == "build":
        run_logged(args, cwd, env, log)
        return
    zip_destination = check_zip_output(project)
    if not runner.is_file():
        raise ValueError("The bundled UniversalFAIRkit runner is missing.")
    duration = float(values.get("duration_seconds", 60))
    interval = float(manifest.get("sample_interval_seconds", 1))
    if not math.isfinite(duration) or duration < 1 or not math.isfinite(interval) or interval <= 0:
        raise ValueError("Use a duration of at least 1 second and a positive sampling interval.")
    entry = {**values, "id": "capture", "cwd": str(cwd), "platform_commands": {"windows": args},
             "environment": env, "duration_seconds": duration}
    for key in ("save_source", "save_target"):
        if entry.get(key):
            entry[key] = expand(entry[key])
    if entry.get("save_target") and not Path(entry["save_target"]).resolve().is_relative_to(run_path.resolve()):
        raise ValueError("Set save_target inside {output} to stage a fresh save copy.")
    frame = values.get("frame_csv")
    if frame:
        frame_path = cwd / expand(frame)
        if frame_path.exists():
            raise ValueError("The frame CSV already exists. Use a unique path such as {output}/frames.csv.")
        entry["platform_frame_csv"] = {"windows": str(frame_path)}
        entry["platform_capture_tools"] = {"windows": values.get("capture_tool", "Frame CSV")}
    run_path.mkdir(parents=True)
    config = run_path / "config.json"
    write_json(config, {"results_dir": str(run_path), "sample_interval_seconds": interval, "runs": [entry]})
    if getattr(sys, "frozen", False):
        # The windowed executable has no Python console streams. Its collector mode opens the job log itself.
        log.write(b"> Starting the bundled UniversalFAIRkit collector\n")
        child = subprocess.run([sys.executable, "--collect", str(runner), str(config), str(log.name)],
                               cwd=cwd, check=False)
        if child.returncode:
            raise RuntimeError(f"The collector exited with code {child.returncode}. See the job log.")
    else:
        run_logged([sys.executable, str(runner), "--config", str(config)], cwd, {}, log)
    if zip_destination and not copy_result_zips([run_path / "capture.zip"], zip_destination / run_path.name):
        raise RuntimeError("The collector did not produce a ZIP to copy. See the job log.")


def run_logged(args, cwd, env, log):
    log.write(("> " + subprocess.list2cmdline(args) + "\n").encode("utf-8"))
    child = subprocess.run(args, cwd=cwd, env={**os.environ, **env}, stdout=log, stderr=subprocess.STDOUT,
                           creationflags=HIDDEN, check=False)
    if child.returncode:
        raise RuntimeError(f"{Path(args[0]).name} exited with code {child.returncode}. See the job log.")


def number(value):
    try:
        result = float(value)
        return result if math.isfinite(result) and result >= 0 else None
    except (TypeError, ValueError):
        return None


def csv_series(raw, x, y):
    if raw is None:
        return []
    points = []
    for row in csv.DictReader(io.StringIO(raw)):
        t, v = number(row.get(x)), number(row.get(y))
        if t is not None and v is not None:
            points.append((t, v))
    return points


def result_records(file_names, read, group, run):
    records = []
    for name in sorted(set(file_names) & {"openworld.json", "openworld-rtoff.json", "prologue.json", "run.json"}):
        try:
            raw = read(name)
            summary = json.loads(raw) if raw else None
        except (ValueError, UnicodeError, OSError, zipfile.BadZipFile):
            continue
        if not isinstance(summary, dict):
            continue
        tag = name.removesuffix(".json")
        frame = summary.get("frame_times") or {}
        game_trace = [] if tag == "run" else csv_series(read(tag + ".csv"), "t", "fps")
        memory_trace = (csv_series(read("samples.csv"), "elapsed_s", "process_rss_mib") if tag == "run"
                        else csv_series(read(tag + ".mem.csv"), "t", "game_ws_mb"))
        memory = [value for _, value in memory_trace]
        records.append({"label": f"{run} / {tag}", "scope": group, "pass": tag,
                        "capture": number(frame.get("avg_fps", summary.get("frametime_avg_fps"))),
                        "game": number(summary.get("avg_fps")),
                        "p99": number(frame.get("p99_ms", summary.get("p99_ms"))),
                        "ram": number(summary.get("ram_ws_peak_mb", max(memory, default=None))),
                        "game_trace": game_trace, "ram_trace": memory_trace,
                        "status": ("Crashed" if summary.get("crashed") else
                                   "World not reached" if summary.get("reached_world") is False else
                                   f"Exit {summary['exit_code']}" if summary.get("exit_code") else "Recorded")})
    return records


def folder_results(folder, scope, label=""):
    if not folder.is_dir():
        return []
    def load(name):
        try:
            return read_text(folder / name)
        except (UnicodeError, OSError):
            return None
    return result_records((p.name for p in folder.iterdir() if p.is_file()), load, scope, label or folder.name)


def zip_results(path):
    with zipfile.ZipFile(path) as archive:
        parents = {}
        for entry in archive.infolist():
            if not entry.is_dir():
                part = PurePosixPath(entry.filename)
                parents.setdefault(part.parent, {})[part.name] = entry
        output = []
        for parent, names in parents.items():
            def load(name):
                entry = names.get(name)
                if not entry or entry.file_size > 32 * 1024 * 1024:
                    return None
                return archive.read(entry).decode("utf-8-sig", errors="replace")
            suffix = "" if parent == PurePosixPath(".") else f" / {parent.name}"
            output.extend(result_records(names, load, "Imported", path.stem + suffix))
        return output


def results(project):
    root = Path(project["root"])
    all_results = []
    if project["mode"] == "activity":
        sessions = [("Current", root / "results")]
        sessions.extend((folder.name, folder / "results") for folder in sorted((root / "old-results").glob("*")))
        for scope, directory in sessions:
            for folder in sorted(directory.glob("*")):
                all_results.extend(folder_results(folder, scope))
    elif project["build_dir"]:
        work = Path(project["build_dir"]) / "benchmark-results" / root.name
        for folder in sorted(work.glob("*/capture")):
            all_results.extend(folder_results(folder, "Custom runs", folder.parent.name))
    for name in project.get("imports", []):
        try:
            all_results.extend(zip_results(Path(name)))
        except (OSError, ValueError, zipfile.BadZipFile):
            continue
    return all_results
