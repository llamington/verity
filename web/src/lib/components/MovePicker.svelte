<script lang="ts">
	import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
	import { Button } from '#lib/components/ui/button/index.js';
	import * as Command from '#lib/components/ui/command/index.js';
	import * as Popover from '#lib/components/ui/popover/index.js';
	import type { Named } from '#lib/verity.js';

	let {
		label,
		moves,
		value = $bindable()
	}: {
		/** Names the field, e.g. "Move 1". */
		label: string;
		moves: Named[];
		/** The move's ID; 0 for an empty slot. */
		value: number;
	} = $props();

	let open = $state(false);

	const name = (m: Named) => m.name ?? `#${m.id}`;
	const current = $derived.by(() => {
		if (!value) return '—';
		return name(moves.find((m) => m.id === value) ?? { id: value, name: undefined });
	});

	/** Letters and digits only, so "uturn" finds U-turn and "mud slap" finds Mud-Slap. */
	const fold = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');

	/** Names that start with the search come first, then names that contain it. */
	function score(_id: string, search: string, keywords?: string[]) {
		const q = fold(search);
		const n = fold(keywords?.[0] ?? '');
		if (n.startsWith(q)) return 1;
		return n.includes(q) ? 0.5 : 0;
	}

	function pick(id: number) {
		value = id;
		open = false;
	}
</script>

{#snippet option(id: number, text: string)}
	<Command.Item
		value={String(id)}
		keywords={[text]}
		data-checked={id === value}
		onSelect={() => {
			pick(id);
		}}
	>
		{text}
	</Command.Item>
{/snippet}

<Popover.Root bind:open>
	<Popover.Trigger>
		{#snippet child({ props })}
			<Button
				{...props}
				variant="outline"
				class="w-full justify-between font-normal"
				role="combobox"
				aria-expanded={open}
				aria-label="{label}: {current}"
			>
				<span class="truncate">{current}</span>
				<ChevronDownIcon class="text-muted-foreground" aria-hidden="true" />
			</Button>
		{/snippet}
	</Popover.Trigger>
	<Popover.Content class="w-(--bits-popover-anchor-width) p-0" aria-label={label}>
		<Command.Root label="Search moves" filter={score} value={String(value)}>
			<!-- 16px on phones: iOS zooms the page when a smaller input is focused. -->
			<Command.Input placeholder="Search moves" class="text-base md:text-sm" />
			<!-- A fixed height: if the list shrank while typing, the popover could flip sides. -->
			<Command.List class="h-[min(18rem,calc(var(--bits-popover-content-available-height)-3rem))]">
				<Command.Empty>No moves found.</Command.Empty>
				<Command.Group>
					{@render option(0, '—')}
					{#each moves as m (m.id)}
						{@render option(m.id, name(m))}
					{/each}
				</Command.Group>
			</Command.List>
		</Command.Root>
	</Popover.Content>
</Popover.Root>
