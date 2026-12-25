"""Screenshot portal v2, explicit user request only. No fallback to a native capture."""
from __future__ import annotations
import secrets
import signal
from .model import local_file

SERVICE='org.freedesktop.portal.Desktop'
DESKTOP='/org/freedesktop/portal/desktop'
SCREENSHOT='org.freedesktop.portal.Screenshot'
REQUEST='org.freedesktop.portal.Request'
PREFIX=DESKTOP+'/request/'


def result_from_response(code, values):
    if code == 1:
        return {'ok':False,'reason':'cancelled'}
    if code != 0:
        return {'ok':False,'reason':'denied','message':'Screenshot was not granted'}
    try:
        path = local_file(values.get('uri'))
    except (ValueError,TypeError):
        return {'ok':False,'reason':'invalid-response','message':'No local screenshot was supplied'}
    return {'ok':True,'value':str(path)}


def acquire(timeout_s=120):
    """Connect only on the explicit capture click. Request handle subscription precedes method call."""
    try:
        from gi.repository import Gio, GLib
    except ImportError:
        return {'ok':False,'reason':'unavailable','message':'Install PyGObject for desktop capture'}
    try:
        bus=Gio.bus_get_sync(Gio.BusType.SESSION,None)
        # Activate portal and discover the deployed interface. This is not a permission grant.
        version=bus.call_sync(SERVICE,DESKTOP,'org.freedesktop.DBus.Properties','Get',
            GLib.Variant('(ss)',(SCREENSHOT,'version')),GLib.VariantType.new('(v)'),
            Gio.DBusCallFlags.NONE,4000,None).unpack()[0]
        if type(version) is not int or version < 2:
            return {'ok':False,'reason':'unsupported','message':'Interactive Screenshot portal v2 required'}
        owner=bus.call_sync('org.freedesktop.DBus','/org/freedesktop/DBus','org.freedesktop.DBus','GetNameOwner',
            GLib.Variant('(s)',(SERVICE,)),GLib.VariantType.new('(s)'),
            Gio.DBusCallFlags.NONE,3000,None).unpack()[0]
    except GLib.Error:
        return {'ok':False,'reason':'unavailable','message':'Screenshot portal is not available in this session'}
    sender=bus.get_unique_name()[1:].replace('.','_')
    token='pentad_'+secrets.token_hex(16)
    expected=PREFIX+sender+'/'+token
    loop=GLib.MainLoop()
    terminal=[]
    def finish(result):
        if not terminal:
            terminal.append(result)
            loop.quit()
    def response(_bus,_sender,_path,_interface,_signal,args):
        try:
            code,values=args.unpack()
            result=result_from_response(code,values)
        except (ValueError,TypeError,AttributeError):
            result={'ok':False,'reason':'invalid-response'}
        finish(result)
    subscription=bus.signal_subscribe(owner,REQUEST,'Response',expected,None,Gio.DBusSignalFlags.NONE,response)
    def close(handle):
        try:
            bus.call_sync(owner,handle,REQUEST,'Close',None,None,Gio.DBusCallFlags.NONE,1500,None)
        except GLib.Error:
            pass
    def stop(reason):
        if not terminal:
            close(expected)
            finish({'ok':False,'reason':reason})
        return GLib.SOURCE_REMOVE
    signal_id=GLib.unix_signal_add(GLib.PRIORITY_HIGH,signal.SIGTERM,stop,'cancelled')
    timeout_id=0
    try:
        try:
            handle=bus.call_sync(owner,DESKTOP,SCREENSHOT,'Screenshot',
                GLib.Variant('(sa{sv})',('',{'handle_token':GLib.Variant('s',token),
                 'interactive':GLib.Variant('b',True)})),GLib.VariantType.new('(o)'),
                Gio.DBusCallFlags.NONE,5000,None).unpack()[0]
        except GLib.Error:
            close(expected)
            return {'ok':False,'reason':'unavailable','message':'The screenshot request failed'}
        if handle != expected:
            # Refuse legacy/mismatched path and close it if it belongs to our connection.
            if handle.startswith(PREFIX+sender+'/'):
                close(handle)
            close(expected)
            return {'ok':False,'reason':'invalid-response','message':'Unexpected screenshot request handle'}
        timeout_id=GLib.timeout_add_seconds(timeout_s,stop,'timeout')
        loop.run()
        return terminal[0] if terminal else {'ok':False,'reason':'unavailable'}
    finally:
        bus.signal_unsubscribe(subscription)
        context=GLib.MainContext.default()
        for source in (signal_id,timeout_id):
            if source and context.find_source_by_id(source) is not None:
                GLib.source_remove(source)
