"""Build the optional platform-specific PNG kernel only on a packager's explicit request."""
import os
from pathlib import Path
import shutil
import subprocess

from setuptools import Extension, setup
from setuptools.command.build_ext import build_ext


class RustExtension(build_ext):
    def build_extension(self, ext):
        target = Path(self.build_temp, 'cargo').resolve()
        subprocess.run([
            'cargo', 'build', '--frozen', '--release', '--lib',
            '--manifest-path', str(Path('native/png-export/Cargo.toml').resolve()),
            '--target-dir', str(target),
        ], check=True)
        output = Path(self.get_ext_fullpath(ext.name))
        output.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(target / 'release/libpentad_capture_png.so', output)


# A source or pure wheel install has no network/Cargo requirement. Compiling a native
# wheel is explicit: missing dependencies then fail the build, not silently produce a stub.
native = os.environ.get('PENTAD_CAPTURE_BUILD_RUST', '0')
if native not in ('0','1'):
    raise SystemExit('PENTAD_CAPTURE_BUILD_RUST must be 0 or 1')
setup(ext_modules=[Extension('pentad_capture.engine._png_kernel', sources=[])] if native == '1' else [],
      cmdclass={'build_ext': RustExtension})
