<script lang="ts">
  import * as Card from '$lib/components/ui/card';
  import { Skeleton } from '$lib/components/ui/skeleton';

  let { label = 'Loading…' }: { label?: string } = $props();
</script>

<Card.Root aria-live="polite" aria-busy="true">
  <Card.Header>
    <Card.Title class="sr-only">{label}</Card.Title>
    <Skeleton class="h-5 w-40" />
    <Skeleton class="h-4 w-64 max-w-full" />
  </Card.Header>
  <Card.Content class="grid gap-3">
    <Skeleton class="h-16 w-full" />
    <Skeleton class="h-16 w-full" />
  </Card.Content>
</Card.Root>
