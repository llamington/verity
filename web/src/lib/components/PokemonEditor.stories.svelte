<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, screen, waitFor } from 'storybook/test';
	import PokemonEditor from './PokemonEditor.svelte';
	import { choices, n, summary } from './fixtures.js';
	import type { EditRequest, Preview } from '#lib/verity.js';

	const how = ['TM/HM', 'TM/HM', 'tutor', 'level up (42)'];
	// Stand-ins for the WASM calls: a level below 10 is "illegal", Master Ball is unsafe.
	function previewOf(e: EditRequest): Preview {
		const illegal = e.level !== undefined && e.level < 10;
		return {
			issue: e.heldItem === 1 ? 'held item not in this game' : undefined,
			legality: {
				status: illegal ? 'illegal' : 'legal',
				reason: undefined,
				checks: illegal ? ['Level'] : [],
				moves: how.map((h) => ({ how: h, valid: true })),
				origin: 'fixed encounter, New Bark Town'
			},
			summary,
			evolutions: []
		};
	}
	const applyOf = (e: EditRequest, legal: boolean) =>
		legal && e.level !== undefined && e.level < 10 ? 'illegal (legal mode)' : undefined;
	const closestOf = (ivs: number[]) => ({
		ivs: ivs.map((v) => v & ~1),
		pid: 0x12345678,
		distance: ivs.filter((v) => v & 1).length
	});
	// Kept here, not only in the args, so the stories can read its calls with their real type.
	const preview = fn(previewOf);

	const { Story } = defineMeta({
		title: 'Summary/PokemonEditor',
		component: PokemonEditor,
		args: {
			summary,
			choices,
			preview,
			apply: fn(applyOf),
			closestIvs: fn(closestOf)
		}
	});

	/** The request the editor would send now (the latest preview call). */
	function lastRequest(): EditRequest {
		return preview.mock.calls.at(-1)?.[0] ?? {};
	}
</script>

<Story name="Gen 4 wild catch" />
<Story name="Gen 5 (no closest IVs)" args={{ closestIvs: undefined }} />
<Story
	name="Bad nickname"
	args={{
		preview: fn(() => {
			throw new Error('nickname: Gen 4 can’t store “€”');
		})
	}}
	play={async ({ canvas, userEvent }) => {
		await userEvent.type(canvas.getByLabelText('Nickname'), 'x');
		await expect(canvas.getByTestId('game-safe')).toHaveTextContent('can’t store');
		await expect(canvas.getByRole('button', { name: 'Apply' })).toBeDisabled();
	}}
/>

<Story
	name="Sends only what changed, clamped"
	play={async ({ canvas, userEvent }) => {
		await expect(lastRequest()).toEqual({});
		await expect(canvas.getByRole('button', { name: 'Apply' })).toBeDisabled();
		const level = canvas.getByLabelText('Level');
		await userEvent.clear(level);
		await userEvent.type(level, '150');
		await expect(lastRequest()).toEqual({ level: 100 });
		await userEvent.clear(canvas.getByLabelText('Friendship'));
		await userEvent.type(canvas.getByLabelText('Friendship'), '70');
		await expect(lastRequest()).toEqual({ level: 100, friendship: 70 });
		await userEvent.click(canvas.getByRole('button', { name: 'Undo changes' }));
		await expect(lastRequest()).toEqual({});
	}}
/>

<Story
	name="Legal mode refuses, game-safe mode applies"
	play={async ({ canvas, userEvent, args }) => {
		const level = canvas.getByLabelText('Level');
		await userEvent.clear(level);
		await userEvent.type(level, '5');
		await expect(canvas.getByTestId('legality')).toHaveTextContent('Illegal');
		await userEvent.click(canvas.getByRole('button', { name: 'Apply' }));
		await expect(args.apply).toHaveBeenLastCalledWith({ level: 5 }, true);
		await expect(canvas.getByTestId('edit-status')).toHaveTextContent(
			'Refused: illegal (legal mode)'
		);
		await userEvent.click(canvas.getByRole('switch'));
		await expect(canvas.getByText('Game-safe mode')).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: 'Apply' }));
		await expect(args.apply).toHaveBeenLastCalledWith({ level: 5 }, false);
		await expect(canvas.getByTestId('edit-status')).not.toHaveTextContent('Refused');
	}}
/>

<Story
	name="Closest IVs send the PID; a hand-set IV drops it"
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('tab', { name: 'Stats' }));
		await userEvent.click(canvas.getByRole('button', { name: 'Closest legal IVs' }));
		await expect(canvas.getByTestId('iv-note')).toHaveTextContent('IV points away');
		// summary.ivs is [11, 3, 8, 23, 26, 29]; the stand-in clears the low bits.
		await expect(lastRequest()).toEqual({
			ivs: [10, 2, 8, 22, 26, 28],
			pid: 0x12345678
		});
		const hp = canvas.getByLabelText('HP IV');
		await userEvent.clear(hp);
		await userEvent.type(hp, '31');
		await waitFor(() => expect(lastRequest().pid).toBeUndefined());
		await expect(lastRequest().ivs?.[0]).toBe(31);
	}}
/>

<Story
	name="Nickname set and reset"
	play={async ({ canvas, userEvent }) => {
		const name = canvas.getByLabelText('Nickname');
		await userEvent.clear(name);
		await userEvent.type(name, 'Blaze');
		await expect(lastRequest()).toEqual({ nickname: 'Blaze' });
		await userEvent.click(canvas.getByRole('button', { name: 'Use species name' }));
		await expect(name).toBeDisabled();
		await expect(lastRequest()).toEqual({ resetNickname: true });
	}}
/>

<Story
	name="Moves, met data and ribbons"
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('tab', { name: 'Moves' }));
		await userEvent.click(canvas.getByRole('combobox', { name: /^Move 1:/ }));
		await userEvent.type(await screen.findByLabelText('Search moves'), 'head');
		await userEvent.click(await screen.findByRole('option', { name: 'Headbutt' }));
		await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
		await expect(lastRequest().moves).toEqual([29, 89, 29, 53]);
		await userEvent.click(canvas.getByRole('tab', { name: 'Met' }));
		await userEvent.selectOptions(canvas.getByLabelText('Met location'), '127'); // Cherrygrove
		await expect(lastRequest().met).toEqual({
			location: 127,
			level: 5,
			date: '2016-05-08'
		});
		await userEvent.click(canvas.getByRole('tab', { name: 'Misc' }));
		await userEvent.click(canvas.getByLabelText('Ribbon 2'));
		await expect(lastRequest().ribbons?.slice(0, 3)).toEqual([true, true, false]);
	}}
/>

<Story
	name="Evolve"
	args={{
		preview: fn((e: EditRequest) => ({
			...previewOf(e),
			evolutions: [
				{ species: n(80, 'Slowbro'), needs: 'level 37', usesItem: undefined },
				{ species: n(199, 'Slowking'), needs: undefined, usesItem: n(221, 'King’s Rock') }
			]
		}))
	}}
	play={async ({ canvas, userEvent, args }) => {
		const slowking = canvas.getByRole('button', { name: 'Slowking' });
		await expect(canvas.getByText('Slowbro needs level 37.')).toBeVisible();
		await userEvent.click(slowking);
		await expect(slowking).toHaveAttribute('aria-pressed', 'true');
		await expect(canvas.getByText('Uses up the held King’s Rock.')).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: 'Apply' }));
		await expect(args.apply).toHaveBeenLastCalledWith({ evolve: 199 }, true);
		// Choosing it again takes it back.
		await userEvent.click(slowking);
		await expect(slowking).toHaveAttribute('aria-pressed', 'false');
		await expect(canvas.getByRole('button', { name: 'Apply' })).toBeDisabled();
	}}
/>

<Story
	name="Evolutions that need a level"
	args={{
		preview: fn((e: EditRequest) => {
			const p = previewOf(e);
			return {
				...p,
				legality: e.evolve
					? { ...p.legality, status: 'illegal', checks: ['Encounter'] }
					: p.legality,
				evolutions: [
					{ species: n(134, 'Vaporeon'), needs: undefined, usesItem: undefined },
					{ species: n(196, 'Espeon'), needs: 'level 19', usesItem: undefined },
					{ species: n(197, 'Umbreon'), needs: 'level 19', usesItem: undefined }
				]
			};
		})
	}}
	play={async ({ canvas, userEvent }) => {
		await expect(canvas.getByText('Espeon and Umbreon need level 19.')).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: 'Espeon' }));
		await expect(canvas.getByTestId('legality')).toHaveTextContent('Illegal');
		await expect(canvas.queryByText('Encounter')).toBeNull();
		await userEvent.click(canvas.getByRole('button', { name: 'Vaporeon' }));
		await expect(canvas.getByText('Encounter')).toBeVisible();
	}}
/>

<Story
	name="Nothing to evolve into"
	play={async ({ canvas }) => {
		await expect(canvas.queryByTestId('evolve')).toBeNull();
	}}
/>

<Story
	name="Switch ability (Gen 4 wild: IVs go with the PID)"
	args={{
		otherAbility: n(18, 'Flash Fire'),
		switchAbility: fn((ivs: number[]) => ({
			ability: 18,
			pid: 0x1234,
			ivs: ivs.map((v) => v & ~1),
			distance: 4,
			ivsTied: true
		}))
	}}
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('button', { name: 'Switch to Flash Fire' }));
		await expect(canvas.getByTestId('ability-note')).toHaveTextContent('IVs by 4 points');
		// summary.ivs is [11, 3, 8, 23, 26, 29].
		const request = { ability: 18, pid: 0x1234, ivs: [10, 2, 8, 22, 26, 28] };
		await expect(lastRequest()).toEqual(request);
		// Taking it back restores the IVs.
		await userEvent.click(canvas.getByRole('button', { name: 'Keep Blaze' }));
		await expect(lastRequest()).toEqual({});
		// A hand-set IV no longer fits the PID, so the switch goes too.
		await userEvent.click(canvas.getByRole('button', { name: 'Switch to Flash Fire' }));
		await userEvent.click(canvas.getByRole('tab', { name: 'Stats' }));
		const hp = canvas.getByLabelText('HP IV');
		await userEvent.clear(hp);
		await userEvent.type(hp, '31');
		await waitFor(() => expect(lastRequest().ability).toBeUndefined());
		await expect(lastRequest().pid).toBeUndefined();
	}}
/>

<Story
	name="Switch ability (IVs free)"
	args={{
		otherAbility: n(18, 'Flash Fire'),
		switchAbility: fn((ivs: number[]) => ({
			ability: 18,
			pid: 0x1234,
			ivs,
			distance: 0,
			ivsTied: false
		}))
	}}
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('button', { name: 'Switch to Flash Fire' }));
		await expect(lastRequest()).toEqual({ ability: 18, pid: 0x1234 });
		// IVs can still be set by hand.
		await userEvent.click(canvas.getByRole('tab', { name: 'Stats' }));
		const hp = canvas.getByLabelText('HP IV');
		await userEvent.clear(hp);
		await userEvent.type(hp, '31');
		await waitFor(() => expect(lastRequest().ivs?.[0]).toBe(31));
		await expect(lastRequest()).toMatchObject({ ability: 18, pid: 0x1234 });
	}}
/>

<Story
	name="Switch ability finds no match"
	args={{
		otherAbility: n(18, 'Flash Fire'),
		switchAbility: fn(() => {
			throw new Error('No legal frame found (try again)');
		})
	}}
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(canvas.getByRole('button', { name: 'Switch to Flash Fire' }));
		await expect(canvas.getByTestId('ability-note')).toHaveTextContent('No switch: No legal frame');
		await expect(lastRequest()).toEqual({});
	}}
/>
