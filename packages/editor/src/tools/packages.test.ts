import { describe, expect, it } from 'vitest';

import { addPackage, applyChange, listPackages, removePackage } from './packages';

const DOC = `\\documentclass{article}
\\usepackage[utf8]{inputenc}
\\usepackage{amsmath, amssymb}
% \\usepackage{hidden}
\\begin{document}
\\usepackage{body}
\\end{document}
`;

describe('package manager', () => {
	it('lists preamble packages, skipping comments and the body', () => {
		const list = listPackages(DOC);
		expect(list.map((p) => p.name)).toEqual(['inputenc', 'amsmath', 'amssymb']);
		expect(list[0]?.options).toBe('utf8');
		expect(list[1]?.siblings).toEqual(['amssymb']);
	});

	it('adds after the last package and refuses duplicates', () => {
		const out = applyChange(DOC, addPackage(DOC, 'graphicx'));
		expect(out).toContain('\\usepackage{amsmath, amssymb}\n\\usepackage{graphicx}\n%');
		expect(addPackage(out, 'graphicx')).toBeNull();
		const withOpts = applyChange(DOC, addPackage(DOC, 'geometry', 'margin=2cm'));
		expect(withOpts).toContain('\\usepackage[margin=2cm]{geometry}');
	});

	it('adds after documentclass, or at the top', () => {
		const bare = '\\documentclass[11pt]{article}\n\\begin{document}\n\\end{document}';
		expect(applyChange(bare, addPackage(bare, 'xcolor'))).toBe(
			'\\documentclass[11pt]{article}\n\\usepackage{xcolor}\n\\begin{document}\n\\end{document}'
		);
		expect(applyChange('', addPackage('', 'xcolor'))).toBe('\\usepackage{xcolor}\n');
		expect(() => addPackage(DOC, 'bad}name')).toThrow();
	});

	it('removes a package line or just the name from a shared one', () => {
		const a = applyChange(DOC, removePackage(DOC, 'inputenc'));
		expect(a).toBe(DOC.replace('\\usepackage[utf8]{inputenc}\n', ''));
		const b = applyChange(DOC, removePackage(DOC, 'amsmath'));
		expect(b).toContain('\\usepackage{amssymb}\n');
		expect(removePackage(DOC, 'hidden')).toBeNull();
	});
});
