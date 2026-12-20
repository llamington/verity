<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, screen, waitFor } from 'storybook/test';
	import MovePicker from './MovePicker.svelte';

	const moves = [
		{ id: 89, name: 'Earthquake' },
		{ id: 53, name: 'Flamethrower' },
		{ id: 29, name: 'Headbutt' },
		{ id: 189, name: 'Mud-Slap' },
		{ id: 57, name: 'Surf' },
		{ id: 369, name: 'U-turn' },
		{ id: 428, name: 'Zen Headbutt' }
	];

	const { Story } = defineMeta({
		title: 'Summary/MovePicker',
		component: MovePicker,
		args: { label: 'Move 1', moves, value: 57 }
	});

	const options = () => screen.queryAllByRole('option').map((o) => o.textContent.trim());
</script>

<Story
	name="Search and pick"
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('combobox', { name: 'Move 1: Surf' }));
		const search = await screen.findByLabelText('Search moves');
		await waitFor(() => expect(options()).toHaveLength(8));
		// Names that start with the search come first.
		await userEvent.type(search, 'head');
		await waitFor(() => expect(options()).toEqual(['Headbutt', 'Zen Headbutt']));
		// Punctuation and spaces don't matter.
		await userEvent.clear(search);
		await userEvent.type(search, 'mud slap');
		await waitFor(() => expect(options()).toEqual(['Mud-Slap']));
		await userEvent.clear(search);
		await userEvent.type(search, 'zzz');
		await expect(await screen.findByText('No moves found.')).toBeVisible();
		await userEvent.clear(search);
		await userEvent.type(search, 'uturn');
		await waitFor(() => expect(options()).toEqual(['U-turn']));
		await userEvent.keyboard('{Enter}');
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		await expect(canvas.getByRole('combobox', { name: 'Move 1: U-turn' })).toBeVisible();
	}}
/>

<Story
	name="Clear a slot"
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('combobox', { name: 'Move 1: Surf' }));
		await userEvent.click(await screen.findByRole('option', { name: '—' }));
		await expect(await canvas.findByRole('combobox', { name: 'Move 1: —' })).toBeVisible();
	}}
/>
