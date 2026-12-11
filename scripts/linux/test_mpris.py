#!/usr/bin/python3
"""Exercise the MPRIS bridge against an actual isolated D-Bus service."""
import json
import os
from pathlib import Path
import subprocess
import threading
import unittest

from gi.repository import Gio, GLib

CLI = os.environ.get("AK820_CLI", str(Path(__file__).resolve().parents[2] / "ak820-agent/target/debug/ak820"))
INTERFACE = '''<node><interface name="org.mpris.MediaPlayer2.Player">
<property name="PlaybackStatus" type="s" access="read"/>
<property name="Metadata" type="a{sv}" access="read"/>
<property name="Position" type="x" access="read"/>
</interface></node>'''


class MprisIntegration(unittest.TestCase):
    def test_real_properties_unicode_position_and_player_exit(self):
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        properties = {
            'PlaybackStatus': GLib.Variant('s', 'Playing'),
            'Metadata': GLib.Variant('a{sv}', {
                'xesam:title': GLib.Variant('s', 'Björk — Jóga'),
                'xesam:artist': GLib.Variant('as', ['Björk']),
                'mpris:length': GLib.Variant('x', 310_000_000),
            }),
            'Position': GLib.Variant('x', 42_000_000),
        }
        registration = bus.register_object('/org/mpris/MediaPlayer2',
            Gio.DBusNodeInfo.new_for_xml(INTERFACE).interfaces[0], None,
            lambda connection, sender, path, iface, name: properties[name], None)
        bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
            'RequestName', GLib.Variant('(su)', ('org.mpris.MediaPlayer2.AK820Test', 0)),
            GLib.VariantType.new('(u)'), Gio.DBusCallFlags.NONE, 1000, None)
        loop = GLib.MainLoop()
        worker = threading.Thread(target=loop.run)
        worker.start()
        try:
            data = json.loads(subprocess.check_output([CLI, 'probe'], timeout=10))
            self.assertIsNone(data['error'])
            self.assertEqual(len(data['sessions']), 1)
            self.assertEqual(data['sessions'][0]['title'], 'Björk — Jóga')
            self.assertEqual(data['sessions'][0]['artist'], 'Björk')
            self.assertEqual(data['sessions'][0]['position_us'], 42_000_000)
            self.assertEqual(data['sessions'][0]['duration_us'], 310_000_000)
            bus.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
                'ReleaseName', GLib.Variant('(s)', ('org.mpris.MediaPlayer2.AK820Test',)),
                GLib.VariantType.new('(u)'), Gio.DBusCallFlags.NONE, 1000, None)
            empty = json.loads(subprocess.check_output([CLI, 'probe'], timeout=10))
            self.assertEqual(empty['sessions'], [])
        finally:
            bus.unregister_object(registration)
            loop.quit()
            worker.join()


if __name__ == '__main__':
    unittest.main()
