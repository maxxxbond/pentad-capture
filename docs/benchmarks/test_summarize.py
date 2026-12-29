"""Tests only. Synthetic values and fake hashes below are never published benchmark data."""
import copy
import unittest
import summarize as s


def test_row(trial, outcome='measured', scalar=1):
    env = {k: 'UNIT TEST PLACEHOLDER' for k in s.ENV_FIELDS}
    env['fixture_sha256'] = '0' * 64
    return {'schema_version': 1, 'trial_id': str(trial), 'scenario': 'UNIT TEST',
            'app': 'TEST ONLY', 'version': 'unit-test', 'binary_sha256': '0' * 64,
            'backend': 'test', 'status': outcome, 'environment': env,
            **({'proof_id': 'unit-test', 'argv': ['not-a-real-executable'],
                'metrics': {'startup_ready_ms': scalar}} if outcome == 'measured'
               else {'reason': 'unit test skip'})}


class ProtocolTests(unittest.TestCase):
    def test_skip_not_zero(self):
        rows = [test_row(i, scalar=i + 1) for i in range(10)] + [test_row(10, 'unsupported')]
        report = s.summarize(rows)[0]
        self.assertEqual(report['metrics']['startup_ready_ms']['median'], 5.5)
        self.assertEqual(report['metrics']['startup_ready_ms']['n'], 10)
        self.assertEqual(report['outcomes']['unsupported'], 1)
        self.assertTrue(report['metrics']['startup_ready_ms']['exploratory_n_lt_30'])

    def test_environment_and_backend_separation(self):
        rows = [test_row(1), test_row(2), test_row(3)]
        rows[1]['environment']['timing_endpoint'] = 'different clock'
        self.assertEqual(len(s.summarize(rows)), 2)
        rows[2]['backend'] = 'different backend'
        self.assertEqual(len(s.summarize(rows)), 3)

    def test_non_measured_with_metric_rejected(self):
        row = test_row(1, 'unverified')
        row['metrics'] = {'startup_ready_ms': 0}
        with self.assertRaises(ValueError):
            s.summarize([row])

    def test_duplicate_trial_id_rejected(self):
        row = test_row(1)
        with self.assertRaises(ValueError):
            s.summarize([row, copy.deepcopy(row)])

    def test_no_proof_rejected(self):
        row = test_row(1)
        del row['proof_id']
        with self.assertRaises(ValueError):
            s.summarize([row])

    def test_only_unsupported(self):
        report = s.summarize([test_row(1, 'unsupported')])[0]
        self.assertEqual(report['metrics'], {})
        self.assertEqual(report['outcomes'], {'unsupported': 1})

if __name__ == '__main__':
    unittest.main()
