"""Makes the generated input and the CSS that Dart Sass 1.101.0 gives for each one."""
import os, re, subprocess
os.chdir(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'in'))
source = open('utilities.scss').read()
# parsing.scss: the configuration and mixins of utilities.scss sixteen times under different names, never used.
once = source[:source.index('// Loop over each breakpoint')]
parts = []
for i in range(16):
    text = once
    for name in re.findall(r'@(?:mixin|function) ([\w-]+)', once):
        text = re.sub(r'(?<![\w$-])' + name + r'(?=\()', f'{name}-{i}', text)
    parts.append(re.sub(r'\$utilities:', f'$utilities-{i}:', text))
open('parsing.scss', 'w').write(''.join(parts) + '.done { a: b; }\n')
open('tiny.scss', 'w').write('a { b: c }\n')
for name in ['utilities', 'functions', 'parsing', 'tiny']:
    subprocess.run(['npx', '-y', 'sass@1.101.0', '--no-source-map', '--quiet', f'{name}.scss', f'{name}.css'], check=True)
    print(name, os.path.getsize(f'{name}.scss'), '->', os.path.getsize(f'{name}.css'))
