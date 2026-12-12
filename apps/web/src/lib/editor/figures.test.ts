import { describe, expect, it } from 'vitest';

import { captionFor, figureBlock, labelFor, missingPreamble } from './figures.svelte.ts';

const DOC = `\\documentclass{article}
\\usepackage[utf8]{inputenc}
\\usepackage{amsmath,graphicx}
\\usepackage[dvipsnames]{tikz}
\\usetikzlibrary{arrows.meta}
\\begin{document}
\\usepackage{pgfplots} in the body does not count
\\end{document}
`;

describe('figure insertion', () => {
	it('adds only the preamble lines a document lacks', () => {
		expect(
			missingPreamble(DOC, [
				'\\usepackage{tikz}',
				'\\usepackage{graphicx}',
				'\\usepackage{pgfplots}',
				'\\usetikzlibrary{arrows.meta}',
				'\\usetikzlibrary{positioning}',
				'\\pgfplotsset{compat=1.18}'
			])
		).toEqual([
			'\\usepackage{pgfplots}',
			'\\usetikzlibrary{positioning}',
			'\\pgfplotsset{compat=1.18}'
		]);
	});

	it('makes captions, labels and the figure block', () => {
		expect(captionFor('A bar chart of 3 methods. Use blue.')).toBe('A bar chart of 3 methods');
		expect(captionFor('Cost in $ & 100% {raw}')).toBe('Cost in   100 raw');
		expect(labelFor('A bar chart of 3 methods')).toBe('fig:a-bar-chart-of');
		expect(labelFor('!!!')).toBe('fig:generated');
		expect(figureBlock('\\begin{tikzpicture}\n\\end{tikzpicture}', 'Cap', 'fig:x')).toBe(
			'\\begin{figure}[htbp]\n  \\centering\n  \\begin{tikzpicture}\n  \\end{tikzpicture}\n  \\caption{Cap}\n  \\label{fig:x}\n\\end{figure}'
		);
	});
});
