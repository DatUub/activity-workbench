from pathlib import Path
from tempfile import TemporaryDirectory
import sys

from PIL import Image

sys.path.insert(0, SPECPATH)
from bench_art import desktop_icon

analysis = Analysis(
    ["benchdesk.py"],
    datas=[("assets/activity-bench-kit.zip", "assets"), ("assets/luna-asset-sheet.png", "assets"),
           ("assets/luna-logo.png", "assets")],
    hiddenimports=[
        "psutil", "pynput", "pynput.keyboard._win32", "pynput.mouse._win32",
        "mss", "mss.tools", "PIL.Image",
    ],
)
python_archive = PYZ(analysis.pure)
with TemporaryDirectory(prefix="luna-icon-") as temporary:
    icon_path = Path(temporary) / "luna.ico"
    with Image.open(Path(SPECPATH) / "assets" / "luna-asset-sheet.png") as sheet:
        desktop_icon(sheet).save(icon_path, sizes=[(16, 16), (32, 32), (48, 48), (128, 128), (256, 256)])
    exe = EXE(
        python_archive,
        analysis.scripts,
        analysis.binaries,
        analysis.datas,
        name="Benchmark Studio",
        icon=str(icon_path),
        console=False,
        upx=False,
    )
