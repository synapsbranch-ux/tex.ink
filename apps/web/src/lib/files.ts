import type { ApiClient } from '@texink/api-client';

/** Lowercase hex SHA-256 of a file, as the upload routes expect. */
export async function sha256Hex(file: Blob): Promise<string> {
	const digest = await crypto.subtle.digest('SHA-256', await file.arrayBuffer());
	return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Sends a file with a presigned request from the server. */
export async function sendPresigned(
	request: { method: string; url: string; headers: string[][] },
	file: Blob
): Promise<void> {
	const response = await fetch(request.url, {
		method: request.method,
		headers: request.headers.map(([name = '', value = '']) => [name, value] as [string, string]),
		body: file
	});
	if (!response.ok) throw new Error(`the upload failed (HTTP ${response.status})`);
}

/** Imports a zip archive as a new project and returns it. */
export async function importZip(api: ApiClient, file: File) {
	const { data: ticket } = await api.POST('/api/v1/imports/zip', {
		body: { file_name: file.name, size: file.size, sha256: await sha256Hex(file) }
	});
	if (!ticket) throw new Error('the server refused the archive');
	if (ticket.request) await sendPresigned(ticket.request, file);
	const { data: project } = await api.POST('/api/v1/imports/zip/{upload}/confirm', {
		params: { path: { upload: ticket.upload_id } },
		body: {}
	});
	if (!project) throw new Error('the import failed');
	return project;
}

/** Downloads a project as a zip through the authenticated client. */
export async function downloadProject(api: ApiClient, id: string, name: string): Promise<void> {
	const { response } = await api.GET('/api/v1/projects/{id}/download', {
		params: { path: { id } },
		parseAs: 'stream'
	});
	const blob = await response.blob();
	const url = URL.createObjectURL(blob);
	const link = document.createElement('a');
	link.href = url;
	link.download = `${name}.zip`;
	link.click();
	setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
