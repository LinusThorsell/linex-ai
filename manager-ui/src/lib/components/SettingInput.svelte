<script lang="ts">
  import { Input } from './ui/input';
  import { Textarea } from './ui/textarea';
  import * as Field from './ui/field';
  import * as NativeSelect from './ui/native-select';
  type Value = string | number | boolean | null;
  type Setting = { mode: 'inherit' } | { mode: 'override'; value: Value };
  let {
    id,
    label,
    value,
    inherited,
    kind = 'text',
    options = [],
    min,
    max,
    error,
    disabled = false,
    onchange,
  }: {
    id: string;
    label: string;
    value: Setting;
    inherited: Value;
    kind?: 'text' | 'number' | 'boolean' | 'select' | 'textarea';
    options?: string[];
    min?: number;
    max?: number;
    error?: string;
    disabled?: boolean;
    onchange: (value: Setting) => void;
  } = $props();
  const effective = $derived(value.mode === 'override' ? value.value : inherited);
  const display = (value: Value) =>
    value === null ? 'Not selected' : value === '' ? '(empty)' : String(value);
  function modeChanged(event: Event) {
    const mode = (event.currentTarget as HTMLSelectElement).value;
    onchange(mode === 'inherit' ? { mode: 'inherit' } : { mode: 'override', value: inherited });
  }
  function changed(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    onchange({
      mode: 'override',
      value:
        kind === 'number'
          ? input.value === ''
            ? 0
            : Number(input.value)
          : kind === 'boolean'
            ? input.value === 'true'
            : input.value,
    });
  }
</script>

<Field.Set>
  <Field.Legend>{label}</Field.Legend>
  <Field.Group>
    <Field.Field>
      <Field.Label for={`${id}-mode`}>{label} source</Field.Label>
      <NativeSelect.Root id={`${id}-mode`} value={value.mode} {disabled} onchange={modeChanged}>
        <NativeSelect.Option value="inherit">Inherit</NativeSelect.Option>
        <NativeSelect.Option value="override">Override</NativeSelect.Option>
      </NativeSelect.Root>
      <Field.Description
        >Inherited: {display(inherited)} · Effective: {kind === 'textarea'
          ? effective === ''
            ? '(empty)'
            : `${new TextEncoder().encode(String(effective ?? '')).length} UTF-8 bytes`
          : display(effective)}</Field.Description
      >
    </Field.Field>
    {#if value.mode === 'override'}
      <Field.Field data-invalid={!!error}>
        <Field.Label for={id}>{label}</Field.Label>
        {#if kind === 'textarea'}
          <Textarea
            {id}
            value={String(value.value ?? '')}
            oninput={changed}
            {disabled}
            aria-invalid={!!error}
            aria-describedby={error ? `${id}-error` : undefined}
            rows={5}
          />
        {:else if kind === 'select' || kind === 'boolean'}
          <NativeSelect.Root
            {id}
            value={String(value.value)}
            onchange={changed}
            {disabled}
            aria-invalid={!!error}
          >
            {#each kind === 'boolean' ? ['true', 'false'] : options as option (option)}
              <NativeSelect.Option value={option}
                >{kind === 'boolean'
                  ? option === 'true'
                    ? 'Enabled'
                    : 'Disabled'
                  : option}</NativeSelect.Option
              >
            {/each}
          </NativeSelect.Root>
        {:else if kind === 'number'}
          <Input
            {id}
            type="number"
            value={Number(value.value)}
            oninput={changed}
            {min}
            {max}
            step={1}
            {disabled}
            aria-invalid={!!error}
            aria-describedby={error ? `${id}-error` : undefined}
          />
        {:else}
          <Input
            {id}
            value={String(value.value ?? '')}
            oninput={changed}
            {disabled}
            aria-invalid={!!error}
            aria-describedby={error ? `${id}-error` : undefined}
          />
        {/if}
        {#if error}<Field.Error id={`${id}-error`}>{error}</Field.Error>{/if}
      </Field.Field>
    {/if}
  </Field.Group>
</Field.Set>
