"""Run the real history store against a disposable copy of the macOS Ren'Py 8.5.3 SDK sample.

Usage: python3 scripts/test-renpy-history.py /path/to/renpy-8.5.3-sdk
"""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
HOOK = r'''
label main_menu:
    return
label qa_play:
    python:
        import os
        mode = os.environ['QA_MODE']
        if mode.startswith("load"):
            renpy.load(mode[4:])
        qa_marker = mode
        persistent.qa_marker = mode
        renpy.save_persistent()
        renpy.save("1-1", extra_info=mode)
        renpy.save("auto-1", extra_info=mode)
        renpy.save("quick-1", extra_info=mode)
        renpy.quit()
label after_load:
    python:
        import os
        with open(os.environ['QA_RESULT'], 'w') as out:
            out.write(qa_marker + '/' + persistent.qa_marker)
        renpy.quit()
'''


def exercise(sdk, work):
    project = work / 'project'
    shutil.copytree(sdk / 'the_question', project)
    script = project / 'game/script.rpy'
    scene = '    scene bg lecturehall\n'
    source = script.read_text()
    if scene not in source or (project / 'game/saves').exists():
        raise RuntimeError('Use a clean SDK copy of The Question.')
    script.write_text(source.replace(scene, scene +
        '    $ qa_marker = __import__("os").environ["QA_MODE"]\n'
        '    $ renpy.checkpoint()\n    call qa_play\n', 1))
    (project / 'game/qa.rpy').write_text(HOOK)
    (work / 'home').mkdir()
    (work / 'data').mkdir()
    live = work / 'data/the_question-7'
    result = work / 'result'

    def play(mode):
        result.unlink(missing_ok=True)
        env = dict(os.environ, HOME=str(work / 'home'), RENPY_PATH_TO_SAVES=str(work / 'data'),
                   QA_RESULT=str(result), QA_MODE=mode, SDL_VIDEODRIVER='dummy',
                   SDL_AUDIODRIVER='dummy', RENPY_RENDERER='sw')
        subprocess.run([sdk / 'lib/py3-mac-universal/renpy', project], cwd=work,
                       env=env, check=True, timeout=45)

    play('original')
    shutil.copytree(live, work / 'first')
    play('newer')
    export = work / 'export'
    subprocess.run(['cargo', 'test', '--manifest-path', 'src-tauri/Cargo.toml', '--lib',
                    'saves::history::tests::real_renpy_roundtrip', '--', '--ignored', '--nocapture'],
                   cwd=ROOT, check=True, env=dict(os.environ, VNCOVE_OLD=str(work / 'first'),
                   VNCOVE_NEW=str(live), VNCOVE_TEST_OUTPUT=str(export)))
    for name, slot, expected in [('copy', '1-2', 'original/newer'),
                                 ('session', '1-1', 'original/newer'),
                                 ('undo', '1-1', 'newer/newer'),
                                 ('progress', '1-1', 'newer/original')]:
        live.rename(work / (name + '-old'))
        (project / 'game/saves').rename(work / (name + '-tree'))
        for dst in (live, live / 'sync', project / 'game/saves'):
            shutil.copytree(export / name, dst)
        play('load' + slot)
        actual = result.read_text()
        if actual != expected:
            raise RuntimeError(f'{name} loaded {actual}, expected {expected}')
        print(f'{name} passed (story/progress = {actual})')


if __name__ == '__main__':
    with tempfile.TemporaryDirectory(prefix='vncove-history-') as folder:
        exercise(Path(sys.argv[1]).resolve(), Path(folder).resolve())
