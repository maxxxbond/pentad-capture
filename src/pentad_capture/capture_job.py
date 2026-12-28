"""Isolated subprocess for explicit acquisition; stdout is one JSON result."""
from __future__ import annotations
import json
import os
from pathlib import Path
import signal
import stat
import sys
import subprocess
# Also support an isolated (-I) invocation from a trusted installed script.
if not __package__:
    sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from pentad_capture.engine import pentad_screenshot as shot
from pentad_capture.model import copy_png
from pentad_capture.portal import acquire
from pentad_capture.native_capture import (native_available, region_available, window_backend,
                                            select_region, select_window, grab_scene)


def _verify_private_png(target):
    info = target.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_nlink != 1:
        raise shot.RequestError('Invalid native screenshot file')
    source,w,h=shot._png(target)
    source.finish()
    os.chmod(target,0o600)
    return w,h


def capture(backend,directory,output=None):
    target=Path(directory)/'source.png'
    info=target.parent.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode)!=0o700 or target.exists() or target.is_symlink():
        raise shot.RequestError('Invalid private capture directory')
    if backend=='portal':
        if output is not None:
            raise shot.RequestError('Portal selection is controlled by the active desktop')
        result=acquire()
        if not result.get('ok'):
            return result
        w,h=copy_png(result['value'],target)
        return {'ok':True,'value':{'width':w,'height':h}}
    if backend not in ('native','native-region','native-window','native-all'):
        raise shot.RequestError('Unknown capture backend')
    if not native_available():
        return {'ok':False,'reason':'unavailable','message':'Native screenshot backend not available; try Screenshot… separately'}
    if backend=='native':
        if not isinstance(output,str) or not output or len(output)>256 or any(ord(c)<32 or ord(c)==127 for c in output):
            raise shot.RequestError('An exact output name is required')
    elif output is not None:
        raise shot.RequestError('Only single-output mode accepts an output')
    if backend=='native-region' and not region_available():
        return {'ok':False,'reason':'unavailable','message':'Native region selection requires slurp'}
    if backend=='native-window' and not (wm:=window_backend()):
        return {'ok':False,'reason':'unavailable','message':'Visible-window selection requires supported Hyprland or Sway and slurp'}
    signal.signal(signal.SIGTERM,shot._cancel_handler)
    signal.signal(signal.SIGINT,shot._cancel_handler)
    try:
        if backend=='native':
            # Same upstream grim argv/renderer, but verify link ownership before chmod.
            grab_scene(target,output=output)
        elif backend=='native-region':
            grab_scene(target,select_region())
        elif backend=='native-window':
            grab_scene(target,select_window(wm))
        elif backend=='native-all':
            grab_scene(target)
        w,h=_verify_private_png(target)
        return {'ok':True,'value':{'width':w,'height':h}}
    except BaseException:
        # A failed/partially written frame never remains selectable in the job directory.
        target.unlink(missing_ok=True)
        raise


def main():
    try:
        if len(sys.argv) not in (3,4):
            raise shot.RequestError('Invalid capture job')
        backend,directory=sys.argv[1:3]
        result=capture(backend,directory,sys.argv[3] if len(sys.argv)==4 else None)
    except shot.HelperCancelled:
        result={'ok':False,'reason':'cancelled'}
    except subprocess.TimeoutExpired:
        result={'ok':False,'reason':'timeout','message':'Screenshot or selection timed out'}
    except (shot.RequestError,OSError,RuntimeError,subprocess.SubprocessError) as err:
        result={'ok':False,'reason':'io','message':str(err)[:300]}
    # GUI owns the directory, and always removes failures/cancellations. Never print image path.
    print(json.dumps(result),flush=True)
    return 0 if result.get('ok') else 1

if __name__=='__main__':
    raise SystemExit(main())
