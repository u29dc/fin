import { loadDashboardPageData } from "#lib/server/dashboard.ts";

export async function load({ url }: { url: URL }) {
	return loadDashboardPageData({ url });
}
