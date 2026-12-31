import json
from pathlib import Path
import unittest
from unittest.mock import patch, Mock

from pentad_capture.tools_client import discover_tools, qr_codes, qr_request


class ToolClientTests(unittest.TestCase):
    def test_one_probe_and_older_tools_graceful(self):
        data={'protocol':1,'operations':[{'id':'image.ocr','missing':[]}, {'id':'image.barcode','missing':[],'readOnly':True,'optionFields':[{'id':'qrOnly','kind':'boolean'}]}]}
        with patch('pentad_capture.tools_client.shutil.which',return_value='/fixture/pentad-tools'),patch('pentad_capture.tools_client.subprocess.run',return_value=Mock(stdout=json.dumps(data).encode())) as probe:
            self.assertEqual(discover_tools(),('/fixture/pentad-tools','/fixture/pentad-tools'))
            probe.assert_called_once_with(['/fixture/pentad-tools','list'],capture_output=True,timeout=3,check=True)
            del data['operations'][1]['optionFields'];probe.return_value.stdout=json.dumps(data).encode()
            self.assertEqual(discover_tools(),('/fixture/pentad-tools',None))
            data['operations'][0]['missing']=['tesseract'];probe.return_value.stdout=json.dumps(data).encode()
            self.assertEqual(discover_tools(),(None,None))
        with patch('pentad_capture.tools_client.shutil.which',return_value=None):self.assertEqual(discover_tools(),(None,None))

    def test_explicit_edited_local_file_and_strict_qr_response(self):
        q=json.loads(qr_request(Path('/fixture/edited image.png')))
        self.assertEqual(q,{'operation':'image.barcode','inputs':['file:///fixture/edited%20image.png'],'options':{'qrOnly':True}})
        a={'type':'QR-Code','inputIndex':0,'text':'  A\r\nB  ','bounds':[1,2,3,4]}
        b={'type':'QR-Code','inputIndex':0,'text':None,'encoding':'base64','dataBase64':'AP+A','bounds':None}
        result={'ok':True,'outputs':[],'truncated':False,'codes':[a,b]}
        self.assertEqual(qr_codes(result),[{'text':a['text'],'bounds':a['bounds']},{'text':None,'dataBase64':'AP+A','bounds':None}])
        for bad in [dict(result,outputs=[{'uri':'file:///unrelated'}]),dict(result,codes=[dict(a,type='EAN-13')]),dict(result,codes=[dict(a,inputIndex=1)]),dict(result,codes=[dict(b,dataBase64='not valid')]),dict(result,codes=[dict(a,text='x'*8193)]),dict(result,truncated='false')]:
            with self.assertRaises(ValueError):qr_codes(bad)
