import { loadTransactionsPageData } from "#lib/server/transactions.ts";

export function load({ url }: { url: URL }) {
	return loadTransactionsPageData({ url });
}
