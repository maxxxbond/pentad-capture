import os, sys, tempfile, time, unittest
from pathlib import Path
from native_startup import mapped_window, proc_group, run_one

class Tests(unittest.TestCase):
    def test_only_new_mapped_matching_group_window(self):
        import re
        base={'address':'0x2','pid':4321,'mapped':True,'class':'capture','hidden':False}
        p=re.compile('capture')
        self.assertTrue(mapped_window([base],{4321},set(),p))
        for changed in ({'address':'old'},{'pid':4322},{'mapped':False},{'hidden':True},{'class':'not-capture'}):
            self.assertFalse(mapped_window([{**base, **changed}],{4321},{'old'},p))

    def test_proc_stat_parsing(self):
        with tempfile.TemporaryDirectory() as d:
            p=Path(d)/'123'; p.mkdir()
            fields=['S','1','123','123']+['0']*18
            fields[11]='7';fields[12]='3';fields[19]='88';fields[21]='32'
            (p/'stat').write_text('123 (process) with ) parens) '+' '.join(fields))
            self.assertEqual(proc_group(123,Path(d))[123]['cpu_ticks'],10)
            self.assertEqual(proc_group(123,Path(d))[123]['start_ticks'],88)
            self.assertEqual(proc_group(124,Path(d)),{})

    def test_guard_existing_window(self):
        spec={'argv':['does-not-exist','{input}'],'window_class':'sample'}
        self.assertEqual(run_one(spec,Path('/tmp/sample.png'),.01,1,.5,
                         query=lambda:[dict(mapped=True,class_='sample',**{'class':'sample'})]),{'status':'blocked_existing_window'})

    def test_missing_executable(self):
        spec={'argv':['no-such-pentad-fixture-binary','{input}'],'window_class':'sample'}
        self.assertEqual(run_one(spec,Path('/tmp/sample.png'),.01,1,.5,query=lambda:[]),{'status':'executable_missing'})

    def test_timeout_and_child_cleanup(self):
        with tempfile.TemporaryDirectory() as d:
            pidfile=Path(d)/'pid'
            script='import os,time,pathlib,sys;pathlib.Path(sys.argv[1]).write_text(str(os.getpid()));time.sleep(30)'
            spec={'argv':[sys.executable,'-c',script,str(pidfile),'{input}'],'window_class':'sample'}
            r=run_one(spec,Path('/tmp/sample.png'),.02,.35,.5,query=lambda:[])
            self.assertEqual(r['status'],'timeout_no_matching_new_window')
            self.assertTrue(pidfile.exists());self.assertEqual(proc_group(int(pidfile.read_text())),{})

    def test_matched_new_group_and_samples(self):
        with tempfile.TemporaryDirectory() as d:
            pidfile=Path(d)/'pid'
            script='import os,time,pathlib,sys;pathlib.Path(sys.argv[1]).write_text(str(os.getpid()));time.sleep(30)'
            spec={'argv':[sys.executable,'-c',script,str(pidfile),'{input}'],'window_class':'sample'}
            def query():
                try: pid=int(pidfile.read_text())
                except (FileNotFoundError,ValueError): return []
                return [{'pid':pid,'mapped':True,'address':'new','class':'sample'}]
            r=run_one(spec,Path('/tmp/sample.png'),.02,2,.5,query=query)
            self.assertEqual(r['status'],'ok');self.assertGreater(r['process_to_observed_mapped_ms'],0)
            self.assertGreater(r['peak_sampled_group_rss_kib'],0)
            self.assertEqual(proc_group(int(pidfile.read_text())),{})

if __name__=='__main__': unittest.main()
