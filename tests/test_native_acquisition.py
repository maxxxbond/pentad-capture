"""Native protocol fixtures: real subprocesses and Qt entry point, synthetic pixels."""
from __future__ import annotations

import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import cairo
from PySide6.QtWidgets import QApplication
from PySide6.QtTest import QTest
from pentad_capture import capture_job, native_capture as native
from pentad_capture.engine import pentad_screenshot as shot
from pentad_capture.gui import Window


def make_png(path):
    surface=cairo.ImageSurface(cairo.FORMAT_ARGB32,16,12)
    cr=cairo.Context(surface);cr.set_source_rgb(.9,.2,.1);cr.paint()
    surface.write_to_png(str(path));surface.finish()


class GeometryTests(unittest.TestCase):
    def test_strict_geometry_negative_coordinates(self):
        self.assertEqual(native.parse_geometry(b'-1920,20 800x500\n'),native.Rect(-1920,20,800,500))
        for malformed in (b'0,0 0x3\n',b'0,0 3x4; echo hi\n',b' 0,0 3x4\n', b'0,0 3x4\n0,0 1x1\n',b'0,0 99999x1',b'999999,0 1x1'):
            with self.subTest(malformed=malformed),self.assertRaises(shot.RequestError):
                native.parse_geometry(malformed)

    def test_hyprland_window_rects_only_visible_workspace(self):
        monitors=[dict(id=1,activeWorkspace=dict(id=4),specialWorkspace=dict(id=-99)),dict(id=2,activeWorkspace=dict(id=7),specialWorkspace=dict(id=0))]
        client=dict(mapped=True,hidden=False,monitor=1,workspace=dict(id=4),at=[-1000,30],size=[900,500])
        clients=[client,{**client,'workspace':dict(id=9)}, {**client,'hidden':True},
                 {**client,'workspace':dict(id=-99),'at':[3,4]}, {**client,'workspace':dict(id=7)},
                 {**client,'monitor':2,'workspace':dict(id=7),'at':[2000,0]}, {**client,'size':['9',1]}]
        self.assertEqual(native.hyprland_rects(clients,monitors),(
            native.Rect(-1000,30,900,500),native.Rect(3,4,900,500),native.Rect(2000,0,900,500)))

    def test_sway_tree_only_visible_windows_not_workspace_containers(self):
        rect=dict(x=-500,y=0,width=500,height=500)
        win=dict(type='con',visible=True,app_id='app',rect=rect)
        tree=dict(type='root',nodes=[dict(type='workspace',visible=True,rect=rect,nodes=[win,{**win,'visible':False}]),
                    dict(type='floating_con',visible=True,window=123,rect=dict(x=1,y=2,width=3,height=4))])
        self.assertEqual(set(native.sway_rects(tree)),{native.Rect(-500,0,500,500),native.Rect(1,2,3,4)})

    def test_window_reject_changes_and_unsupplied_selection(self):
        rect=native.Rect(0,0,4,4)
        with patch.object(native,'window_rects',side_effect=[(rect,),()]),patch.object(native,'bounded_command',return_value=(0,b'0,0 4x4')):
            with self.assertRaisesRegex(shot.RequestError,'changed'):native.select_window('hyprland')
        with patch.object(native,'window_rects',return_value=(rect,)),patch.object(native,'bounded_command',return_value=(0,b'0,0 4x5')):
            with self.assertRaisesRegex(shot.RequestError,'changed'):native.select_window('hyprland')

    def test_bounded_subprocess_output(self):
        with self.assertRaisesRegex(shot.RequestError,'exceeds'):
            native.bounded_command([sys.executable,'-c','import sys; sys.stdout.write("x" * 100000)'],limit=96)
        with self.assertRaises(subprocess.TimeoutExpired):
            native.bounded_command([sys.executable,'-c','import time; time.sleep(2)'],timeout=.03)


class NativeFixture(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory();self.addCleanup(self.tmp.cleanup)
        self.root=Path(self.tmp.name)
        self.image=self.root/'fixture.png';make_png(self.image)
        self.log=self.root/'calls.jsonl'
        self.bin=self.root/'bin';self.bin.mkdir()
        for program,code in {
            'slurp': '''\nimport sys\nif os.environ.get('FIXTURE_CANCEL')=='1':sys.exit(1)\nif os.environ.get('FIXTURE_WAIT')=='1':\n import time; time.sleep(90)\nif '-r' in sys.argv:\n assert sys.stdin.read()=='-100,20 10x8\\n'\nprint(os.environ.get('FIXTURE_RECT','-100,20 10x8'))\n''',
            'grim': '''\nimport shutil\nshutil.copyfile(os.environ['FIXTURE_IMAGE'],sys.argv[-1])\nif os.environ.get('FIXTURE_FAIL')=='1':sys.exit(1)\n''',
            'hyprctl': '''\nif sys.argv[2]=='clients':\n print(json.dumps([dict(mapped=True,hidden=False,monitor=1,workspace=dict(id=1),at=[-100,20],size=[10,8])]))\nelif sys.argv[2]=='monitors':\n print(json.dumps([dict(id=1,activeWorkspace=dict(id=1),specialWorkspace=dict(id=0))]))\nelse:sys.exit(1)\n''',
        }.items():
            file=self.bin/program
            file.write_text('#!'+sys.executable+'\nimport os,sys,json\nwith open(os.environ["FIXTURE_LOG"],"a") as f:f.write(json.dumps([os.path.basename(sys.argv[0])]+sys.argv[1:])+"\\n")\n'+code)
            file.chmod(0o700)
        self.env={**os.environ,'PATH':str(self.bin)+':'+os.environ.get('PATH',''),
                  'FIXTURE_IMAGE':str(self.image),'FIXTURE_LOG':str(self.log),
                  'XDG_CURRENT_DESKTOP':'Hyprland','WAYLAND_DISPLAY':'fixture-wayland','HYPRLAND_INSTANCE_SIGNATURE':'fixture'}
        for k in ('FLATPAK_ID','SWAYSOCK','NIRI_SOCKET','MANGO_INSTANCE_SIGNATURE'):
            self.env.pop(k,None)

    def calls(self):
        return [json.loads(x) for x in self.log.read_text().splitlines()] if self.log.exists() else []

    def start(self,backend,output=None,extra=None):
        directory=self.root/'job';directory.mkdir(mode=0o700)
        argv=[sys.executable,'-I',str(Path(capture_job.__file__)),backend,str(directory)]
        if output is not None:argv.append(output)
        p=subprocess.Popen(argv,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env={**self.env,**(extra or {})})
        self.addCleanup(p.communicate,timeout=5);self.addCleanup(lambda: p.kill() if p.poll() is None else None)
        return p,directory

    def run_capture(self,backend,output=None,extra=None):
        p,directory=self.start(backend,output,extra)
        out,err=p.communicate(timeout=10)
        return json.loads(out),directory,p.returncode

    def test_region_uses_compositor_logical_geometry(self):
        r,d,code=self.run_capture('native-region')
        self.assertTrue(r['ok'],r);self.assertEqual(code,0)
        self.assertEqual(r['value'],{'width':16,'height':12})
        self.assertEqual(self.calls(),[['slurp','-f',native.FORMAT],['grim','-l','0','-g','-100,20 10x8',str(d/'source.png')]])
        self.assertEqual((d/'source.png').stat().st_mode&0o777,0o600)

    def test_all_uses_native_compositor_layout(self):
        r,d,_=self.run_capture('native-all');self.assertTrue(r['ok'],r)
        self.assertEqual(self.calls(),[['grim','-l','0',str(d/'source.png')]])

    def test_exact_display(self):
        r,d,_=self.run_capture('native','DP-2');self.assertTrue(r['ok'],r)
        self.assertEqual(self.calls(),[['grim','-l','0','-o','DP-2',str(d/'source.png')]])

    def test_window_rechecks_geometry_after_selection(self):
        r,d,_=self.run_capture('native-window');self.assertTrue(r['ok'],r)
        calls=self.calls()
        self.assertEqual([x[0] for x in calls],['hyprctl','hyprctl','slurp','hyprctl','hyprctl','grim'])
        self.assertEqual(calls[-1],['grim','-l','0','-g','-100,20 10x8',str(d/'source.png')])

    def test_cancel_does_not_capture(self):
        r,d,code=self.run_capture('native-region',extra={'FIXTURE_CANCEL':'1'})
        self.assertEqual(r['reason'],'cancelled');self.assertNotEqual(code,0)
        self.assertEqual(len(self.calls()),1);self.assertFalse((d/'source.png').exists())

    def test_invalid_selector_result_no_capture(self):
        r,d,_=self.run_capture('native-region',extra={'FIXTURE_RECT':'0,0 1x0'})
        self.assertFalse(r['ok']);self.assertEqual(len(self.calls()),1);self.assertFalse((d/'source.png').exists())

    def test_failed_grim_removes_partial_output(self):
        r,d,_=self.run_capture('native-all',extra={'FIXTURE_FAIL':'1'})
        self.assertFalse(r['ok']);self.assertFalse((d/'source.png').exists());self.assertEqual(len(self.calls()),1)

    def test_sigterm_during_selector_no_capture(self):
        p,d=self.start('native-region',extra={'FIXTURE_WAIT':'1'})
        until=time.monotonic()+5
        while time.monotonic()<until and not self.log.exists():time.sleep(.02)
        self.assertTrue(self.log.exists())
        p.terminate();out,_=p.communicate(timeout=5)
        self.assertEqual(json.loads(out)['reason'],'cancelled');self.assertEqual(len(self.calls()),1)
        self.assertFalse((d/'source.png').exists())

    def test_unavailable_never_falls_back(self):
        r,d,_=self.run_capture('native-all',extra={'WAYLAND_DISPLAY':''})
        self.assertEqual(r['reason'],'unavailable');self.assertFalse((d/'source.png').exists());self.assertEqual(self.calls(),[])

    def test_gui_entrypoint_region_real_helper(self):
        app=QApplication.instance() or QApplication([])
        with patch.dict(os.environ,self.env,clear=True):
            window=Window();window.show()
            self.addCleanup(window.close)
            self.assertTrue(window.request_mode('region',delay=0))
            for _ in range(100):
                if window.job_temp is None:break
                QTest.qWait(50)
            self.assertIsNone(window.job_temp);self.assertIsNotNone(window.document,window.status.text())
            self.assertEqual((window.preview.width(),window.preview.height()),(16,12))
            self.assertEqual([x[0] for x in self.calls()],['slurp','grim'])

    def test_gui_delay_cancel_keeps_previous_document(self):
        app=QApplication.instance() or QApplication([])
        with patch.dict(os.environ,self.env,clear=True):
            window=Window(str(self.image));window.show();self.addCleanup(window.close)
            old=window.document
            self.assertTrue(window.request_mode('all',delay=1));window.cancel_job();QTest.qWait(1300)
            self.assertIs(window.document,old);self.assertIsNone(window.job_temp);self.assertEqual(self.calls(),[])
