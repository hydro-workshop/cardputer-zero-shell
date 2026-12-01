"""Load the last production Python baseline for comparisons and historical fixtures."""
from contextlib import contextmanager
from io import BytesIO
from pathlib import Path
import subprocess
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
PYTHON_BASELINE = "b4a1ac82e33cb0da6bc6db1c9e8b81d397b091ac"


@contextmanager
def baseline():
    with tempfile.TemporaryDirectory(prefix="cz-python-baseline-", dir=ROOT) as folder:
        source = Path(folder)
        raw = subprocess.check_output(["git", "-C", ROOT, "archive", PYTHON_BASELINE])
        with tarfile.open(fileobj=BytesIO(raw)) as archive:
            archive.extractall(source, filter="data")
        yield source
