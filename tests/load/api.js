// k6: the API under steady load from signed-in people opening the
// dashboard and a project. Run by measure.mjs with BASE, TOKEN and PROJECT.
//   k6 run -e BASE=... -e TOKEN=... -e PROJECT=... api.js
import http from 'k6/http';
import { check } from 'k6';

export const options = {
	scenarios: {
		readers: {
			executor: 'constant-vus',
			vus: Number(__ENV.VUS || 20),
			duration: __ENV.DURATION || '30s'
		}
	},
	thresholds: {
		http_req_failed: ['rate<0.01'],
		'http_req_duration{name:me}': ['p(95)<100'],
		'http_req_duration{name:projects}': ['p(95)<150'],
		'http_req_duration{name:files}': ['p(95)<150']
	}
};

const params = (name) => ({
	headers: { authorization: `Bearer ${__ENV.TOKEN}` },
	tags: { name }
});

export default function () {
	const api = `${__ENV.BASE}/api/v1`;
	check(http.get(`${api}/me`, params('me')), { me: (r) => r.status === 200 });
	check(http.get(`${api}/projects`, params('projects')), { projects: (r) => r.status === 200 });
	check(http.get(`${api}/projects/${__ENV.PROJECT}/files`, params('files')), {
		files: (r) => r.status === 200
	});
}
