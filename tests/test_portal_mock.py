"""Exercise real acquire() with deterministic GLib signal delivery, no D-Bus socket."""
import unittest
from unittest.mock import patch
from gi.repository import Gio, GLib
from pentad_capture.portal import acquire,DESKTOP,REQUEST,SCREENSHOT,PREFIX

class Bus:
    def __init__(self,mode,interrupt=None):
        self.mode=mode;self.calls=[];self.interrupt=interrupt
        self.subscription=None;self.callback=None;self.signal_id=None
    def get_unique_name(self):return ':1.23'
    def signal_subscribe(self,owner,interface,member,path,*args):
        self.calls.append(('subscribe',owner,path))
        self.subscription=path;self.callback=args[-1]
        return 1
    def signal_unsubscribe(self,_):self.calls.append(('unsubscribe',))
    def call_sync(self,owner,path,interface,method,args,*rest):
        self.calls.append((method,owner,path))
        if method=='Get':return GLib.Variant('(v)',(GLib.Variant('u',2),))
        if method=='GetNameOwner':return GLib.Variant('(s)',(':1.45',))
        if method=='Close':return GLib.Variant('()',())
        assert method=='Screenshot'
        parent,options=args.unpack()
        assert options['interactive'] is True
        handle=PREFIX+'1_23/'+options['handle_token']
        assert self.subscription==handle and owner==':1.45'
        if self.mode=='interrupt':
            GLib.idle_add(self.interrupt)
        elif self.mode!='timeout':
            code=1 if self.mode=='cancel' else 2 if self.mode=='deny' else 0
            values={'uri':GLib.Variant('s','file:///tmp/test.png')}
            def respond():
                self.callback(None,':1.45',handle,REQUEST,'Response',GLib.Variant('(ua{sv})',(code,values)))
                return GLib.SOURCE_REMOVE
            GLib.idle_add(respond)
        return GLib.Variant('(o)',(handle,))

class PortalTests(unittest.TestCase):
    def go(self,mode):
        bus=Bus(mode)
        original=GLib.unix_signal_add
        def register(priority,sig,handler,*args):
            bus.interrupt=lambda:handler(*args)
            return original(priority,sig,handler,*args)
        with patch.object(Gio,'bus_get_sync',return_value=bus), patch.object(GLib,'unix_signal_add',side_effect=register):
            result=acquire(timeout_s=1)
        self.assertEqual(len([c for c in bus.calls if c[0]=='Screenshot']),1)
        self.assertLess(next(i for i,c in enumerate(bus.calls) if c[0]=='subscribe'),
                        next(i for i,c in enumerate(bus.calls) if c[0]=='Screenshot'))
        self.assertEqual(bus.calls[-1],('unsubscribe',))
        return result,bus.calls
    def test_success_and_early_signal(self):
        r,c=self.go('success');self.assertEqual(r,{'ok':True,'value':'/tmp/test.png'})
        self.assertFalse(any(x[0]=='Close' for x in c))
    def test_cancel_and_denied_do_not_reinvoke(self):
        for mode,reason in [('cancel','cancelled'),('deny','denied')]:
            r,c=self.go(mode);self.assertEqual(r['reason'],reason)
    def test_interrupt_closes_handle(self):
        r,c=self.go('interrupt');self.assertEqual(r['reason'],'cancelled')
        self.assertEqual(len([x for x in c if x[0]=='Close']),1)
    def test_timeout_closes_handle(self):
        r,c=self.go('timeout');self.assertEqual(r['reason'],'timeout')
        self.assertEqual(len([x for x in c if x[0]=='Close']),1)
