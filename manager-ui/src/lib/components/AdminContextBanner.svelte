<script lang="ts">
  import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
  import * as Alert from '$lib/components/ui/alert';
  import { Button } from '$lib/components/ui/button';

  let {
    description,
    returnHref,
    returnLabel,
  }: { description: string; returnHref?: string; returnLabel?: string } = $props();
</script>

<Alert.Root
  role="status"
  aria-label="Platform administrator context"
  class="border-primary/20 bg-muted/50 has-data-[slot=alert-action]:pr-2.5"
>
  <ShieldCheckIcon aria-hidden="true" />
  <Alert.Title>Platform Administrator</Alert.Title>
  <Alert.Description>{description}</Alert.Description>
  {#if returnHref && returnLabel}
    <Alert.Action class="static col-start-2 mt-2 justify-self-start">
      <Button href={returnHref} variant="outline" size="sm">{returnLabel}</Button>
    </Alert.Action>
  {/if}
</Alert.Root>
