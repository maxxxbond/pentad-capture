from pathlib import Path
import tempfile,unittest,os,json,subprocess,sys,signal,time,stat
from unittest.mock import patch
import cairo
from pentad_capture.model import Document,copy_png,local_file
from pentad_capture.portal import result_from_response
from pentad_capture import capture_job
from pentad_capture.engine import pentad_screenshot as shot

def image(path,w=120,h=80):
    surface=cairo.ImageSurface(cairo.FORMAT_ARGB32,w,h)
    c=cairo.Context(surface);c.set_source_rgb(1,1,1);c.paint()
    c.set_source_rgb(0.1,0.2,0.9);c.rectangle(3,3,7,9);c.fill()
    surface.write_to_png(str(path));surface.finish()

def pixel(path,x,y):
    surf=cairo.ImageSurface.create_from_png(str(path));i=y*surf.get_stride()+x*4
    b,g,r,a=surf.get_data()[i:i+4];surf.finish();return (r,g,b,a)

class ModelTests(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root=Path(self.temp.name)
        self.source=self.root/'source.png'
        image(self.source)
    def test_edit_render_undo_original_unchanged(self):
        original=self.source.read_bytes()
        doc=Document(self.source);self.addCleanup(doc.close)
        self.assertTrue(doc.box('crop',(2,2),(22,18)))
        self.assertTrue(doc.box('redact',(3,3),(10,12)))
        p=doc.save(self.root)
        self.assertEqual(shot._png_size(p),(20,16))
        self.assertEqual(pixel(p,3,3),(17,17,17,255))
        self.assertEqual(self.source.read_bytes(),original)
        self.assertEqual(stat.S_IMODE(p.stat().st_mode),0o600)
        self.assertTrue(doc.undo())
        q=doc.save(self.root)
        self.assertNotEqual(p,q);self.assertEqual(pixel(q,3,3),pixel(self.source,5,5))
    def test_document_owns_single_validated_snapshot_decode_until_close(self):
        original=self.source.read_bytes()
        with patch.object(shot,'_png',wraps=shot._png) as decode:
            doc=Document(self.source);self.addCleanup(doc.close)
            snapshot=doc.path
            decode.assert_called_once_with(snapshot)
            self.assertEqual(snapshot.read_bytes(),original)
            self.assertEqual(stat.S_IMODE(snapshot.stat().st_mode),0o600)
            self.assertEqual(stat.S_IMODE(snapshot.parent.stat().st_mode),0o700)
            self.source.unlink()
            before=doc.render()
            self.assertTrue(doc.box('crop',(2,2),(22,18)))
            edited=doc.save(self.root)
            self.assertEqual(shot._png_size(edited),(20,16))
            self.assertTrue(doc.undo())
            self.assertEqual(doc.render(),before)
            self.assertEqual(decode.call_count,1)
            doc.close()
            self.assertFalse(snapshot.parent.exists())

    def test_copy_only_releases_surface_and_malformed_snapshot_is_removed(self):
        from unittest.mock import Mock
        real_decode=shot._png
        decoded=[]
        def decode(path):
            surface,w,h=real_decode(path)
            lease=Mock(wraps=surface);decoded.append(lease)
            return lease,w,h
        target=self.root/'copied.png'
        with patch.object(shot,'_png',side_effect=decode) as count:
            self.assertEqual(copy_png(self.source,target),(120,80))
            count.assert_called_once_with(target)
        decoded[0].finish.assert_called_once_with()
        self.assertEqual(target.read_bytes(),self.source.read_bytes())
        self.assertEqual(stat.S_IMODE(target.stat().st_mode),0o600)
        broken=self.root/'truncated.png';broken.write_bytes(self.source.read_bytes()[:30])
        rejected=self.root/'rejected.png'
        with self.assertRaises((ValueError,cairo.Error)):
            copy_png(broken,rejected)
        self.assertFalse(rejected.exists())
        self.assertEqual(broken.read_bytes(),self.source.read_bytes()[:30])

    def test_invalid_load_preserves_existing_destination_and_rejects_nonlocal(self):
        dest=self.root/'fixed.png';dest.write_bytes(b'old')
        with self.assertRaises(FileExistsError):copy_png(self.source,dest)
        self.assertEqual(dest.read_bytes(),b'old')
        for uri in ['https://example.invalid/file.png','file://other/tmp/p.png','file:///tmp/p.png?x=6']:
            with self.assertRaises(ValueError):local_file(uri)
        bad=self.root/'wrong.png';bad.write_bytes(b'bad')
        with self.assertRaises(ValueError):Document(bad)
    def test_native_availability_is_not_implicit_permission(self):
        yes=lambda _: '/usr/bin/grim'
        env={'XDG_CURRENT_DESKTOP':'Hyprland','WAYLAND_DISPLAY':'wayland-1'}
        self.assertTrue(capture_job.native_available(env,yes))
        self.assertFalse(capture_job.native_available({**env,'FLATPAK_ID':'org.example'},yes))
        self.assertFalse(capture_job.native_available({'XDG_CURRENT_DESKTOP':'GNOME','WAYLAND_DISPLAY':'a'},yes))
        self.assertFalse(capture_job.native_available(env,lambda x:None))
        dest=self.root/'capture';dest.mkdir(mode=0o700)
        with patch.object(capture_job,'acquire',return_value={'ok':False,'reason':'cancelled'}),patch.object(shot,'_grab') as grab:
            self.assertEqual(capture_job.capture('portal',dest)['reason'],'cancelled')
            grab.assert_not_called();self.assertFalse((dest/'source.png').exists())
    def test_mock_native_capture_reuses_upstream_argv(self):
        dest=self.root/'capture';dest.mkdir(mode=0o700)
        def run(argv,**kw):
            self.assertEqual(argv[:-1],['grim','-l','0','-o','DP-1'])
            image(Path(argv[-1]));return subprocess.CompletedProcess(argv,0,b'',b'')
        with patch.object(capture_job,'native_available',return_value=True),patch.object(shot,'_run_command',side_effect=run):
            self.assertEqual(capture_job.capture('native',dest,'DP-1')['value'],{'width':120,'height':80})
        self.assertEqual((dest/'source.png').stat().st_mode&0o777,0o600)
    def test_signal_codes_fail_closed(self):
        self.assertEqual(result_from_response(1,{'uri':self.source.as_uri()})['reason'],'cancelled')
        self.assertEqual(result_from_response(2,{'uri':self.source.as_uri()})['reason'],'denied')
        self.assertEqual(result_from_response(0,{'uri':'https://example.invalid'} )['reason'],'invalid-response')
        self.assertEqual(result_from_response(0,{'uri':self.source.as_uri()})['value'],str(self.source))

@unittest.skipUnless(os.environ.get('PENTAD_CAPTURE_FAKE_BUS')=='1','Isolated D-Bus test explicitly enabled')
class PortalIntegration(unittest.TestCase):
    setUp = ModelTests.setUp
    def run_portal(self,mode,terminate=False):
        marker=self.root/'marker'
        child=Path(__file__).with_name('fake_portal.py')
        env=dict(os.environ)
        server=subprocess.Popen([sys.executable,str(child),self.source.as_uri(),mode,str(marker)],
            stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
        self.addCleanup(server.communicate,timeout=5);self.addCleanup(server.terminate)
        import select
        self.assertTrue(select.select([server.stdout],[],[],5)[0],'Portal fixture did not start')
        self.assertEqual(server.stdout.readline(),b'READY\n')
        directory=self.root/'capture';directory.mkdir(mode=0o700)
        helper=Path(capture_job.__file__)
        process=subprocess.Popen([sys.executable,'-I',str(helper),'portal',str(directory)],stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        self.addCleanup(process.communicate,timeout=5);self.addCleanup(process.terminate)
        if terminate:
            deadline=time.monotonic()+6
            while not marker.exists() and time.monotonic()<deadline: time.sleep(.02)
            self.assertTrue(marker.exists())
            process.terminate()
        out,err=process.communicate(timeout=10)
        result=json.loads(out)
        return result,directory,marker
    def test_real_dbus_early_signal(self):
        r,d,m=self.run_portal('success')
        self.assertTrue(r['ok'],r)
        self.assertEqual(shot._png_size(d/'source.png'),(120,80))
        self.assertTrue(m.exists())
    def test_real_dbus_cancel_does_not_read_uri(self):
        r,d,m=self.run_portal('cancel')
        self.assertEqual(r['reason'],'cancelled');self.assertFalse((d/'source.png').exists())
    def test_real_dbus_denial(self):
        r,d,m=self.run_portal('deny')
        self.assertEqual(r['reason'],'denied');self.assertFalse((d/'source.png').exists())
    def test_real_dbus_reject_non_file_uri(self):
        r,d,m=self.run_portal('bad')
        self.assertEqual(r['reason'],'invalid-response');self.assertFalse((d/'source.png').exists())
    def test_terminate_closes_portal_request_no_capture(self):
        r,d,m=self.run_portal('wait',True)
        self.assertEqual(r['reason'],'cancelled');self.assertFalse((d/'source.png').exists())
        self.assertTrue(Path(str(m)+'.closed').exists())
