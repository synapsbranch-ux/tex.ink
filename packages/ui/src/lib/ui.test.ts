import { cleanup, render, screen } from '@testing-library/svelte';
import { createRawSnippet } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';

import { Alert, Badge, Button, cn } from './index';

afterEach(cleanup);

const text = (value: string) => createRawSnippet(() => ({ render: () => `<span>${value}</span>` }));

describe('cn', () => {
	it('lets later Tailwind classes win', () => {
		const hidden = false;
		expect(cn('px-2 py-1', hidden && 'hidden', 'px-4')).toBe('py-1 px-4');
	});
});

describe('Button', () => {
	it('renders a button with type="button" by default', () => {
		render(Button, { children: text('Save') });
		const button = screen.getByRole('button', { name: 'Save' });
		expect(button.tagName).toBe('BUTTON');
		expect(button.getAttribute('type')).toBe('button');
	});

	it('renders a link when given href', () => {
		render(Button, { href: '/projects', children: text('Projects') });
		const link = screen.getByRole('link', { name: 'Projects' });
		expect(link.getAttribute('href')).toBe('/projects');
	});

	it('drops the href of a disabled link', () => {
		render(Button, { href: '/projects', disabled: true, children: text('Projects') });
		const link = screen.getByRole('link', { name: 'Projects' });
		expect(link.hasAttribute('href')).toBe(false);
		expect(link.getAttribute('aria-disabled')).toBe('true');
	});

	it('applies the variant classes', () => {
		render(Button, { variant: 'destructive', children: text('Delete') });
		expect(screen.getByRole('button').className).toContain('bg-destructive');
	});
});

describe('Alert', () => {
	it('announces destructive alerts', () => {
		render(Alert, { variant: 'destructive', children: text('Compile failed') });
		expect(screen.getByRole('alert').textContent).toContain('Compile failed');
	});
});

describe('Badge', () => {
	it('renders its content', () => {
		render(Badge, { children: text('Owner') });
		expect(screen.getByText('Owner')).toBeTruthy();
	});
});
