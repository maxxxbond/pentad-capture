"""Isolated test D-Bus service. Never run on a live session bus."""
from gi.repository import Gio, GLib
import sys
from pathlib import Path
from pentad_capture.portal import SERVICE,DESKTOP,SCREENSHOT,REQUEST,PREFIX
uri,mode,marker=sys.argv[1:]
bus=Gio.bus_get_sync(Gio.BusType.SESSION,None)
loop=GLib.MainLoop()
iface=Gio.DBusNodeInfo.new_for_xml(f"""<node>
<interface name="{SCREENSHOT}">
<property name="version" type="u" access="read"/>
<method name="Screenshot"><arg type="s" direction="in"/><arg type="a{{sv}}" direction="in"/><arg type="o" direction="out"/></method>
</interface></node>""").interfaces[0]
request_iface=Gio.DBusNodeInfo.new_for_xml(f"""<node><interface name="{REQUEST}">
<method name="Close"/><signal name="Response"><arg type="u"/><arg type="a{{sv}}"/></signal>
</interface></node>""").interfaces[0]
def close(_bus,_sender,_path,_interface,_method,_params,invocation):
    Path(marker+'.closed').write_text('closed')
    invocation.return_value(GLib.Variant('()',()))
def method(_bus,sender,_path,_interface,method,params,invocation):
    parent,options=params.unpack()
    assert method=='Screenshot' and options.get('interactive') is True
    handle=PREFIX+sender[1:].replace('.','_')+'/'+options['handle_token']
    bus.register_object(handle,request_iface,close,None,None)
    code=1 if mode=='cancel' else 2 if mode=='deny' else 0
    values={'uri':GLib.Variant('s',uri if mode!='bad' else 'https://example.invalid/a.png')}
    Path(marker).write_text('requested')
    if mode!='wait':
        bus.emit_signal(sender,handle,REQUEST,'Response',GLib.Variant('(ua{sv})',(code,values)))
    # Response may happen before method return. Client must subscribe before invocation.
    invocation.return_value(GLib.Variant('(o)',(handle,)))
def get_property(*args):return GLib.Variant('u',2)
bus.register_object(DESKTOP,iface,method,get_property,None)
def acquired(*args): print('READY',flush=True)
Gio.bus_own_name_on_connection(bus,SERVICE,Gio.BusNameOwnerFlags.NONE,acquired,None)
loop.run()
