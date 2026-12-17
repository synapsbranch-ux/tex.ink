import ActivityIcon from '@lucide/svelte/icons/activity';
import BuildingIcon from '@lucide/svelte/icons/building-2';
import ChartIcon from '@lucide/svelte/icons/chart-column';
import CpuIcon from '@lucide/svelte/icons/cpu';
import FolderIcon from '@lucide/svelte/icons/folder';
import GaugeIcon from '@lucide/svelte/icons/gauge';
import InfinityIcon from '@lucide/svelte/icons/infinity';
import LayersIcon from '@lucide/svelte/icons/layers';
import MegaphoneIcon from '@lucide/svelte/icons/megaphone';
import ScrollTextIcon from '@lucide/svelte/icons/scroll-text';
import UsersIcon from '@lucide/svelte/icons/users';
import type { Component } from 'svelte';

export interface NavItem {
	/** Route inside the console, without the /admin base. */
	href:
		| '/'
		| '/stats'
		| '/users'
		| '/projects'
		| '/teams'
		| '/ai'
		| '/workers'
		| '/plans'
		| '/lifetime'
		| '/banners'
		| '/audit';
	label: string;
	icon: Component;
}

/** The console's sections, in sidebar order. The AI page uses a plain gauge:
 * it reports spend, it is not an assistant. */
export const NAV: { group: string; items: NavItem[] }[] = [
	{
		group: 'Platform',
		items: [
			{ href: '/', label: 'Overview', icon: ActivityIcon },
			{ href: '/stats', label: 'Statistics', icon: ChartIcon }
		]
	},
	{
		group: 'Accounts',
		items: [
			{ href: '/users', label: 'Users', icon: UsersIcon },
			{ href: '/projects', label: 'Projects', icon: FolderIcon },
			{ href: '/teams', label: 'Organizations', icon: BuildingIcon }
		]
	},
	{
		group: 'Operations',
		items: [
			{ href: '/ai', label: 'AI usage', icon: GaugeIcon },
			{ href: '/workers', label: 'Compile workers', icon: CpuIcon },
			{ href: '/plans', label: 'Plans', icon: LayersIcon },
			{ href: '/lifetime', label: 'Lifetime deals', icon: InfinityIcon },
			{ href: '/banners', label: 'Banners', icon: MegaphoneIcon },
			{ href: '/audit', label: 'Audit log', icon: ScrollTextIcon }
		]
	}
];
