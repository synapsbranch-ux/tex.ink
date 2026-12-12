/**
 * Built-in completion data. Snippets use CodeMirror's `${}` fields: the
 * cursor jumps from one to the next with Tab.
 */

export interface CommandInfo {
	/** Without the backslash. */
	name: string;
	snippet?: string;
	detail?: string;
	/** Completion section. */
	section: string;
}

const c = (
	section: string,
	entries: [name: string, snippet?: string, detail?: string][]
): CommandInfo[] => entries.map(([name, snippet, detail]) => ({ name, snippet, detail, section }));

export const COMMANDS: CommandInfo[] = [
	...c('Structure', [
		['part', 'part{${title}}'],
		['chapter', 'chapter{${title}}'],
		['section', 'section{${title}}'],
		['subsection', 'subsection{${title}}'],
		['subsubsection', 'subsubsection{${title}}'],
		['paragraph', 'paragraph{${title}}'],
		['begin', 'begin{${environment}}\n\t${}\n\\end{${environment}}'],
		['item', 'item ${}'],
		['label', 'label{${key}}'],
		['caption', 'caption{${text}}'],
		['footnote', 'footnote{${text}}'],
		['maketitle'],
		['tableofcontents'],
		['appendix'],
		['title', 'title{${title}}'],
		['author', 'author{${name}}'],
		['date', 'date{${\\today}}'],
		['today'],
		['newpage'],
		['clearpage'],
		['centering'],
		['noindent'],
		['par']
	]),
	...c('References', [
		['ref', 'ref{${}}'],
		['eqref', 'eqref{${}}'],
		['pageref', 'pageref{${}}'],
		['autoref', 'autoref{${}}', 'hyperref'],
		['cref', 'cref{${}}', 'cleveref'],
		['Cref', 'Cref{${}}', 'cleveref'],
		['cite', 'cite{${}}'],
		['citep', 'citep{${}}', 'natbib'],
		['citet', 'citet{${}}', 'natbib'],
		['parencite', 'parencite{${}}', 'biblatex'],
		['textcite', 'textcite{${}}', 'biblatex'],
		['autocite', 'autocite{${}}', 'biblatex'],
		['bibliography', 'bibliography{${}}'],
		['bibliographystyle', 'bibliographystyle{${plain}}'],
		['printbibliography'],
		['addbibresource', 'addbibresource{${}}', 'biblatex'],
		['url', 'url{${}}', 'hyperref'],
		['href', 'href{${url}}{${text}}', 'hyperref']
	]),
	...c('Files', [
		['input', 'input{${}}'],
		['include', 'include{${}}'],
		['includegraphics', 'includegraphics[width=${\\linewidth}]{${}}', 'graphicx'],
		['usepackage', 'usepackage{${}}'],
		['documentclass', 'documentclass{${article}}']
	]),
	...c('Text', [
		['textbf', 'textbf{${}}'],
		['textit', 'textit{${}}'],
		['emph', 'emph{${}}'],
		['underline', 'underline{${}}'],
		['texttt', 'texttt{${}}'],
		['textsc', 'textsc{${}}'],
		['textsf', 'textsf{${}}'],
		['textrm', 'textrm{${}}'],
		['textsuperscript', 'textsuperscript{${}}'],
		['textsubscript', 'textsubscript{${}}'],
		['small'],
		['large'],
		['Large'],
		['huge'],
		['footnotesize'],
		['hspace', 'hspace{${1em}}'],
		['vspace', 'vspace{${1em}}'],
		['newline'],
		['linewidth'],
		['textwidth']
	]),
	...c('Math', [
		['frac', 'frac{${}}{${}}'],
		['dfrac', 'dfrac{${}}{${}}', 'amsmath'],
		['sqrt', 'sqrt{${}}'],
		['sum', 'sum_{${}}^{${}}'],
		['prod', 'prod_{${}}^{${}}'],
		['int', 'int_{${}}^{${}}'],
		['lim', 'lim_{${}}'],
		['infty'],
		['partial'],
		['nabla'],
		['cdot'],
		['cdots'],
		['ldots'],
		['times'],
		['leq'],
		['geq'],
		['neq'],
		['approx'],
		['equiv'],
		['in'],
		['subseteq'],
		['to'],
		['mapsto'],
		['forall'],
		['exists'],
		['mathbb', 'mathbb{${}}', 'amssymb'],
		['mathcal', 'mathcal{${}}'],
		['mathrm', 'mathrm{${}}'],
		['mathbf', 'mathbf{${}}'],
		['text', 'text{${}}', 'amsmath'],
		['left', 'left( ${} \\right)'],
		['alpha'],
		['beta'],
		['gamma'],
		['delta'],
		['epsilon'],
		['varepsilon'],
		['theta'],
		['lambda'],
		['mu'],
		['pi'],
		['sigma'],
		['phi'],
		['omega'],
		['Gamma'],
		['Delta'],
		['Sigma'],
		['Omega']
	]),
	...c('Definitions', [
		['newcommand', 'newcommand{\\\\${name}}{${definition}}'],
		['renewcommand', 'renewcommand{\\\\${name}}{${definition}}'],
		['newenvironment', 'newenvironment{${name}}{${begin}}{${end}}'],
		['DeclareMathOperator', 'DeclareMathOperator{\\\\${name}}{${text}}', 'amsmath']
	])
];

export interface EnvironmentInfo {
	name: string;
	/** Body inserted between \begin and \end. */
	body?: string;
	/** Text right after \begin{name}, such as an argument. */
	args?: string;
	detail?: string;
}

export const ENVIRONMENTS: EnvironmentInfo[] = [
	{ name: 'document' },
	{ name: 'abstract' },
	{ name: 'itemize', body: '\\item ${}' },
	{ name: 'enumerate', body: '\\item ${}' },
	{ name: 'description', body: '\\item[${term}] ${}' },
	{
		name: 'figure',
		args: '[${htbp}]',
		body: '\\centering\n\\includegraphics[width=${\\linewidth}]{${file}}\n\\caption{${caption}}\n\\label{fig:${label}}'
	},
	{
		name: 'table',
		args: '[${htbp}]',
		body: '\\centering\n\\caption{${caption}}\n\\label{tab:${label}}\n\\begin{tabular}{${ll}}\n${}\n\\end{tabular}'
	},
	{ name: 'tabular', args: '{${ll}}', body: '${}' },
	{ name: 'equation', body: '${}' },
	{ name: 'equation*', body: '${}', detail: 'amsmath' },
	{ name: 'align', body: '${}', detail: 'amsmath' },
	{ name: 'align*', body: '${}', detail: 'amsmath' },
	{ name: 'gather', body: '${}', detail: 'amsmath' },
	{ name: 'multline', body: '${}', detail: 'amsmath' },
	{ name: 'cases', body: '${} & ${}', detail: 'amsmath' },
	{ name: 'matrix', body: '${}', detail: 'amsmath' },
	{ name: 'pmatrix', body: '${}', detail: 'amsmath' },
	{ name: 'bmatrix', body: '${}', detail: 'amsmath' },
	{ name: 'center', body: '${}' },
	{ name: 'flushleft', body: '${}' },
	{ name: 'flushright', body: '${}' },
	{ name: 'quote', body: '${}' },
	{ name: 'quotation', body: '${}' },
	{ name: 'verbatim', body: '${}' },
	{ name: 'minipage', args: '{${0.5\\linewidth}}', body: '${}' },
	{ name: 'theorem', body: '${}', detail: 'amsthm' },
	{ name: 'lemma', body: '${}', detail: 'amsthm' },
	{ name: 'proof', body: '${}', detail: 'amsthm' },
	{ name: 'definition', body: '${}', detail: 'amsthm' },
	{ name: 'thebibliography', args: '{${99}}', body: '\\bibitem{${key}} ${}' },
	{ name: 'frame', args: '{${title}}', body: '${}', detail: 'beamer' },
	{ name: 'tikzpicture', body: '${}', detail: 'tikz' },
	{ name: 'lstlisting', body: '${}', detail: 'listings' },
	{ name: 'minted', args: '{${python}}', body: '${}', detail: 'minted' }
];

/** Widely used packages, offered after \usepackage{. */
export const PACKAGES: [name: string, detail: string][] = [
	['amsmath', 'Mathematics'],
	['amssymb', 'Math symbols'],
	['amsthm', 'Theorems'],
	['mathtools', 'Math extensions'],
	['graphicx', 'Images'],
	['xcolor', 'Colours'],
	['hyperref', 'Links'],
	['cleveref', 'Smart references'],
	['geometry', 'Page layout'],
	['booktabs', 'Table rules'],
	['tabularx', 'Flexible tables'],
	['longtable', 'Multi-page tables'],
	['multirow', 'Table cells over rows'],
	['array', 'Table columns'],
	['caption', 'Captions'],
	['subcaption', 'Sub-figures'],
	['float', 'Float placement'],
	['tikz', 'Drawings'],
	['pgfplots', 'Plots'],
	['siunitx', 'Units and numbers'],
	['biblatex', 'Bibliography'],
	['natbib', 'Citations'],
	['babel', 'Languages'],
	['fontenc', 'Font encoding'],
	['inputenc', 'Input encoding'],
	['lmodern', 'Latin Modern fonts'],
	['microtype', 'Typography'],
	['listings', 'Code listings'],
	['minted', 'Highlighted code'],
	['enumitem', 'List layout'],
	['fancyhdr', 'Headers and footers'],
	['setspace', 'Line spacing'],
	['parskip', 'Paragraph spacing'],
	['csquotes', 'Quotations'],
	['url', 'URLs'],
	['todonotes', 'To-do notes'],
	['algorithm2e', 'Algorithms'],
	['fontspec', 'System fonts (XeLaTeX, LuaLaTeX)'],
	['unicode-math', 'Unicode math (XeLaTeX, LuaLaTeX)'],
	['glossaries', 'Glossaries']
];
