"""Isolated subprocess for explicit acquisition; stdout is one JSON result."""
from __future__ import annotations
import json
import os
from pathlib import Path
import shutil
import signal
import sys
import subprocess
# Also support an isolated (-I) invocation from a trusted installed script.
if not __package__:
    sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from pentad_capture.engine import pentad_screenshot as shot
from pentad_capture.model import copy_png
from pentad_capture.portal import acquire

def native_available(env=None,which=shutil.which):
    env=os.environ if env is None else env
    names=set(env.get('XDG_CURRENT_DESKTOP','').lower().split(':'))
    # This is only an eligibility hint, never a support claim. grim must still succeed.
    known=bool(names & {'hyprland','niri','sway','mango','mangowc'}) or any(
        env.get(k) for k in ('HYPRLAND_INSTANCE_SIGNATURE','NIRI_SOCKET','SWAYSOCK','MANGO_INSTANCE_SIGNATURE'))
    return bool(known and env.get('WAYLAND_DISPLAY') and which('grim') and
                not env.get('FLATPAK_ID') and not Path('/.flatpak-info').exists())

def capture(backend,directory,output=None):
    target=Path(directory)/'source.png'
    info=target.parent.lstat()
    import stat
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode)!=0o700 or target.exists() or target.is_symlink():
        raise shot.RequestError('Invalid private capture directory')
    if backend=='portal':
        result=acquire()
        if not result.get('ok'):
            return result
        w,h=copy_png(result['value'],target)
    elif backend=='native':
        if not native_available():
            return {'ok':False,'reason':'unavailable','message':'Native screenshot backend not available'}
        if not isinstance(output,str) or not output or len(output)>256 or '\0' in output:
            raise shot.RequestError('An output is required')
        signal.signal(signal.SIGTERM,shot._cancel_handler)
        signal.signal(signal.SIGINT,shot._cancel_handler)
        # Proven upstream adapter. No shell, capture only the explicitly selected output.
        record=shot._grab(output,target.parent,shot.TIMEOUT)
        source,w,h=shot._png(target)
        source.finish()
    else:
        raise shot.RequestError('Unknown capture backend')
    return {'ok':True,'value':{'width':w,'height':h}}

def main():
    directory=None
    try:
        if len(sys.argv) not in (3,4):
            raise shot.RequestError('Invalid capture job')
        backend,directory=sys.argv[1:3]
        result=capture(backend,directory,sys.argv[3] if len(sys.argv)==4 else None)
    except shot.HelperCancelled:
        result={'ok':False,'reason':'cancelled'}
    except (shot.RequestError,OSError,RuntimeError,subprocess.SubprocessError) as err:
        result={'ok':False,'reason':'io','message':str(err)[:300]}
    # GUI owns the directory, and always removes failures/cancellations. Never print image path.
    print(json.dumps(result),flush=True)
    return 0 if result.get('ok') else 1

if __name__=='__main__':
    raise SystemExit(main())
