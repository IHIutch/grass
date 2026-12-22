"""Checks every binary in bin/ against Dart Sass, then times them.
usage: measure.py check | warm | cold [NAME=COMMAND ...]   (cold also times the named commands)"""
import os, random, shlex, statistics, subprocess, sys, time
os.chdir(os.path.dirname(os.path.abspath(__file__)))
INPUTS = ['utilities', 'functions', 'parsing']
BINS = sorted(os.listdir('bin'))

def check():
    bad = [(b, i) for b in BINS for i in INPUTS + ['tiny']
           if subprocess.run([f'bin/{b}', f'in/{i}.scss'], capture_output=True).stdout != open(f'in/{i}.css', 'rb').read()]
    print('all the same as Dart Sass:', ' '.join(BINS)) if not bad else sys.exit(f'WRONG {bad}')

def warm():
    """The median compile of 40, after 40 warm-ups, in each of 5 processes."""
    times, jobs = {}, [(b, i, m) for b in BINS for i in INPUTS for m in ['keep', 'fresh']]
    for _ in range(5):
        random.shuffle(jobs)
        for job in jobs:
            out = subprocess.run([f'bin/{job[0]}', f'in/{job[1]}.scss', '80', job[2]], capture_output=True, text=True).stdout
            times.setdefault(job, []).append(int(out.split()[0]) / 1e6)
    mid = {k: statistics.median(v) for k, v in times.items()}
    print(f"{'ms, arrays kept / new':22}", *(f'{i:>13}' for i in INPUTS), 'geometric mean')
    for b in BINS:
        mean = [statistics.geometric_mean([mid[b, i, m] for i in INPUTS]) for m in ['keep', 'fresh']]
        print(f'{b:22}', *(f"{mid[b, i, 'keep']:7.3f}/{mid[b, i, 'fresh']:.3f}" for i in INPUTS), f'{mean[0]:.2f}/{mean[1]:.2f}')

def cold():
    commands = {b: [f'bin/{b}'] for b in BINS} | {n: shlex.split(c) for n, c in (a.split('=', 1) for a in sys.argv[2:])}
    times, jobs = {}, [(c, i) for c in commands for i in ['tiny'] + INPUTS]
    for _ in range(25):
        random.shuffle(jobs)
        for c, i in jobs:
            start = time.perf_counter()
            subprocess.run(commands[c] + [f'in/{i}.scss'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
            times.setdefault((c, i), []).append((time.perf_counter() - start) * 1e3)
    print(f"{'ms, whole process':22}", *(f'{i:>10}' for i in ['tiny'] + INPUTS))
    for c in commands:
        print(f'{c:22}', *(f'{statistics.median(times[c, i]):10.2f}' for i in ['tiny'] + INPUTS))

{'check': check, 'warm': warm, 'cold': cold}[sys.argv[1]]()
