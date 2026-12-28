import type { QueryClient, QueryKey } from "@tanstack/react-query";

/**
 * Shows what a change answered with. A screen reads itself again now and then. Such a read can start before the change
 * and end after it, and it would put the old state back.
 */
export async function showReply<T>(queryClient: QueryClient, queryKey: QueryKey, reply: T) {
  await queryClient.cancelQueries({ queryKey, exact: true });
  queryClient.setQueryData<T>(queryKey, reply);
}
