"""Regression tests for read-only Godot outfit imports (no GPU needed)."""
from contextlib import redirect_stderr, redirect_stdout
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch

from preview_youzipet import (appearance_payload, expression_layers, load_appearance,
                              main, manifest_role, outfit_layers, parse_appearance,
                              save_appearance, tint_rgba, linked_side_rgba, _hair_gradient_rgba,
                              _heterochromia_rgba, _item_color_index, _item_color_rgba, write_outfit_bundle)
from PIL import Image


class AppearanceTest(unittest.TestCase):
    def test_hidden_paired_tail_skips_render_but_stays_editable(self):
        from preview_youzipet import editor_layers
        tail = dict(id='copy', category='ponytail', sourceTemplate='l10', sprites=['a', 'b'])
        catalog = dict(items=[tail], skinIds=[], palettes=[],
                       sprites=[dict(id=k, itemId='copy', order=i) for i, k in enumerate('ab')])
        sides = dict(left=False, right=False)
        look = dict(selected={'ponytail': 'copy'}, colors={}, ponytailSides={'copy': sides})
        self.assertEqual(outfit_layers(catalog, look), [])
        self.assertEqual(len(editor_layers(catalog, look)), 2)
        for side in ('left', 'right'):
            sides[side] = True
            self.assertEqual(len(outfit_layers(catalog, look)), 2)
            sides[side] = False
        del tail['sourceTemplate']
        self.assertEqual(len(outfit_layers(catalog, look)), 2)

    def test_skin_override_distinguishes_explicit_original_from_legacy_dye(self):
        from preview_youzipet import skin_overrides_dye
        item = dict(id='ear', category='ears', skinLinked=True)
        self.assertFalse(skin_overrides_dye(item, {'colors': {'skin': '#112233'}}))
        self.assertTrue(skin_overrides_dye(item, {'skinTone': 0}))
        self.assertTrue(skin_overrides_dye(item, {'customSkinColor': '#112233'}))
        self.assertTrue(skin_overrides_dye(item, {'skinLinks': {'ear': True}}))
        self.assertFalse(skin_overrides_dye(item, {'skinTone': 1, 'skinLinks': {'ear': False}}))

    def test_tracked_mouth_overrides_only_one_state_and_keeps_pet_reactions(self):
        ids = ['l56', 'l57', 'l58', 'l59', 'l60', 'p57_059', 'p57_060', 'p52_069', 'copy']
        catalog = {'items': [dict(id=k, category='mouth', sprites=[k]) for k in ids],
                   'sprites': [dict(id=k, itemId=k, order=10) for k in ids], 'palettes': []}
        copy = catalog['items'][-1]
        def roles(key, fang=False, live=True):
            look = dict(selected={'mouth': key}, colors={}, fangEnabled=fang)
            return {role: sprite['id'] for sprite, *_, role in expression_layers(
                catalog, look, tracked_mouth=live)}
        self.assertEqual(roles('l59', live=False), {'open_mouth': 'l56', 'wow_mouth': 'l57'})
        for key, closed, opened in [('l59', 'l57', 'l59'), ('l60', 'p57_059', 'l60'),
                                    ('p57_059', 'p57_059', 'p57_060'), ('copy', 'copy', 'l56')]:
            self.assertEqual(roles(key), dict(open_mouth='l56', wow_mouth='l57',
                                              tracked_closed=closed, tracked_open=opened))
        copy['sourceTemplate'] = 'l59'
        self.assertEqual(roles('copy')['tracked_open'], 'copy')
        self.assertEqual(roles('copy')['tracked_closed'], 'l57')
        copy['mouthOpen'] = 'p52_069'
        self.assertEqual(roles('copy')['tracked_closed'], 'copy')
        self.assertEqual(roles('copy')['tracked_open'], 'p52_069')
        self.assertEqual(roles('l58', fang=True)['tracked_open'], 'p52_069')

    def test_dominant_color_merges_alpha_and_respects_scan_order(self):
        from preview_youzipet import dominant_opaque_color
        a, b = (20, 30, 40), (50, 60, 70)
        image = Image.new('RGBA', (5, 1))
        self.assertIsNone(dominant_opaque_color(image))
        image.putdata([a + (241,), b + (255,), b + (255,), a + (250,), a + (240,)])
        self.assertEqual(dominant_opaque_color(image), b)
        image.putpixel((4, 0), a + (255,))
        self.assertEqual(dominant_opaque_color(image), a)
        varied = Image.new('RGBA', (8194, 1))
        varied.putdata([(i >> 8, i & 255, 0, 255) for i in range(8193)] + [(32, 0, 0, 241)])
        self.assertEqual(dominant_opaque_color(varied), (32, 0, 0))

    def test_two_editors_append_without_reassigning_saved_color_indexes(self):
        from preview_youzipet import load_free_colors, register_free_color
        with tempfile.TemporaryDirectory() as directory:
            saved = Path(directory) / 'appearance.json'
            first, second = [{'color': ''}], [{'color': ''}]
            self.assertEqual(register_free_color(first, saved, '#ab1234'), 1)
            self.assertEqual(register_free_color(second, saved, '#cd5678'), 2)
            self.assertEqual(register_free_color(first, saved, '#cd5678'), 2)
            self.assertEqual(first, second)
            restored = [{'color': ''}]
            load_free_colors(restored, saved)
            self.assertEqual(restored, first)
            path = saved.with_name('wardrobe-colors.json')
            for changed in ('["#ffffff"]', '[invalid'):
                path.write_text(changed)
                with self.assertRaises(OSError):
                    register_free_color(first, saved, '#111111')
                self.assertEqual(path.read_text(), changed)
                self.assertEqual(first, second)

    def test_free_rgb_registration_is_ordered_deduplicated_and_atomic(self):
        from preview_youzipet import load_free_colors, register_free_color
        with tempfile.TemporaryDirectory() as directory:
            saved = Path(directory) / 'appearance.json'
            colors = saved.with_name('wardrobe-colors.json')
            palette = [{'color': ''}, {'color': '#AABBCC'}]
            for invalid in [None, 42, '#fff', '112233', '#123456 ', '#xx1234']:
                self.assertEqual(register_free_color(palette, saved, invalid), 0)
            self.assertEqual(register_free_color(palette, saved, '#aabbcc'), 1)
            self.assertFalse(colors.exists())
            colors.write_text(json.dumps(['#AABBCC', '#0102FF', None, '#0102ff', '#112233']))
            load_free_colors(palette, saved)
            load_free_colors(palette, saved)
            self.assertEqual([p['color'] for p in palette], ['', '#AABBCC', '#0102ff', '#112233'])
            before = colors.read_bytes()
            with patch('pathlib.Path.replace', side_effect=OSError('full')):
                with self.assertRaises(OSError):
                    register_free_color(palette, saved, '#ffeedd')
            self.assertEqual(len(palette), 4)
            self.assertEqual(colors.read_bytes(), before)
            self.assertEqual(register_free_color(palette, saved, '#FFEEDD'), 4)
            self.assertEqual(json.loads(colors.read_text()), ['#0102ff', '#112233', '#ffeedd'])
            self.assertFalse(saved.exists())

    def test_linked_shading_reuses_pixels_without_mixing_source_color(self):
        image = Image.new('RGBA', (8, 1))
        samples = [(162, 162, 162, 127), (0, 0, 0, 255), (255, 255, 255, 1), (7, 8, 9, 0)]
        image.putdata(samples * 2)
        result = linked_side_rgba(image, (20, 150, 220))
        expected = [(20, 150, 220, 127), (0, 12, 82, 255), (99, 229, 255, 1), (7, 8, 9, 0)]
        self.assertEqual(result.tobytes(), bytes(v for pixel in expected * 2 for v in pixel))

    def test_shading_cache_preserves_alpha_and_handles_more_than_4096_colors(self):
        colors = [(n % 256, n // 256, 90, 255) for n in range(4100)]
        colors.extend([colors[0], colors[-1], (0, 0, 90, 127), (0, 0, 90, 0)] * 2)
        image = Image.new('RGBA', (len(colors), 1))
        image.putdata(colors)
        palettes = [{'color': ''}, {'color': '#8040ff'}]
        for base in (40, 110):
            result = _item_color_rgba(image, {'baseLum': base}, {'category': 'tail'}, 1, palettes)
            expected = bytearray()
            for r, g, b, a in colors:
                d = (r * .2126 + g * .7152 + b * .0722 - base) * .85
                for value, dye in zip((r, g, b), (128, 64, 255)):
                    expected.append(max(0, min(255, round(value * .08 + (dye + d) * .92))) if a else value)
                expected.append(a)
            self.assertEqual(result.tobytes(), bytes(expected))
        self.assertEqual(image.tobytes(), bytes(v for pixel in colors for v in pixel))

    def test_legacy_wig_moves_to_headwear_with_dye_and_capacity_limit(self):
        wig = 'p57_007'
        for old, expected in [('hat', ['hat', wig]), (['a', 'b', 'c', 'd', 'e'], ['a', 'b', 'c', 'd', wig]),
                              ([wig, 'hat'], [wig, 'hat'])]:
            data = dict(selected=dict(back=wig, headwear=old), colors=dict(back=7, headwear=2))
            look = parse_appearance(json.dumps(data).encode(), 'old')
            self.assertEqual(look['selected'], dict(back='l05', headwear=expected))
            self.assertEqual(look['itemColors'], {wig: 7})
            self.assertEqual(parse_appearance(appearance_payload(look), 'old'), look)
        data = dict(selected=dict(back=wig), colors=dict(back=7), itemColors={wig: 0, 'hat': 4})
        self.assertEqual(parse_appearance(json.dumps(data).encode(), 'old')['itemColors'], data['itemColors'])
        self.assertEqual(parse_appearance(b'{"selected":{"back":"p57_007"}}', 'old')['itemColors'], {wig: 0})

    def test_manual_order_uses_adjusted_bow_as_anchor_for_unlisted_layers(self):
        self.catalog['items'].append(dict(id='n062', category='topAcc', order=2, sprites=['bow']))
        self.catalog['sprites'].append(dict(id='bow', itemId='n062', order=2))
        look = dict(selected=dict(topAcc=['n062'], dress='dress'), colors={}, layerOrder=['n062'])
        rows = outfit_layers(self.catalog, look) + expression_layers(self.catalog, look)
        ranks = {row[0]['id']: row[3] for row in rows}
        self.assertLess(ranks['dress'], ranks['bow'])
        self.assertLess(ranks['smile'], ranks['bow'])

    def test_saved_layer_order_overrides_items_and_expression_sheets(self):
        data = {'selected': {'hat': 'hat', 'dress': 'dress'}, 'colors': {},
                'layerOrder': ['dress', 'hat', 'hat', [], 'missing', 'l55']}
        look = parse_appearance(json.dumps(data).encode(), 'test')
        self.assertEqual(json.loads(appearance_payload(look))['layerOrder'],
                         ['dress', 'hat', 'missing', 'l55'])
        self.catalog['items'][1]['sprites'].append('trim')
        self.catalog['sprites'].append({'id': 'trim', 'order': 5, 'itemId': 'hat'})
        rows = outfit_layers(self.catalog, look) + expression_layers(self.catalog, look)
        ranks = {row[0]['id']: row[3] for row in rows}
        self.assertLess(ranks['body'], ranks['dress'])
        self.assertLess(ranks['dress'], ranks['hat'])
        self.assertLess(ranks['hat'], ranks['trim'])
        self.assertLess(ranks['trim'], ranks['smile'])
        self.assertLess(ranks['smile'], ranks['open'])
        look['layerOrder'] = ['missing']
        self.assertEqual(outfit_layers(self.catalog, look),
                         outfit_layers(self.catalog, dict(look, layerOrder=[])))

    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        self.path = Path(self.scratch.name) / '原版 存档.json'
        self.catalog = {
            'skinIds': ['body'],
            'items': [
                {'id': 'body', 'category': 'skin', 'skin': True, 'sprites': ['body']},
                {'id': 'hat', 'category': 'hat', 'sprites': ['hat']},
                {'id': 'dress', 'category': 'dress', 'sprites': ['dress']},
                {'id': 'sleeve', 'category': 'sleeves', 'sprites': ['sleeve']},
                {'id': 'l55', 'category': 'eyes', 'sprites': ['smile']},
                {'id': 'l56', 'category': 'mouth', 'sprites': ['open']},
                {'id': 'l53', 'category': 'eyes', 'sprites': ['wow_eyes']},
                {'id': 'l57', 'category': 'mouth', 'sprites': ['wow_mouth']},
                {'id': 'l54', 'category': 'eyes', 'sprites': ['closed_eyes']},
            ],
            'sprites': [{'id': key, 'order': z, 'itemId': item} for key, z, item in
                        [('body', 1, 'body'), ('hat', 2, 'hat'), ('dress', 3, 'dress'),
                         ('sleeve', 9, 'sleeve'), ('smile', 10, 'l55'), ('open', 11, 'l56'),
                         ('wow_eyes', 12, 'l53'), ('wow_mouth', 13, 'l57'),
                         ('closed_eyes', 14, 'l54')]],
            'palettes': [{'color': ''}, {'color': '#ff6600'}],
        }

    def test_android_eye_white_dye_overrides_only_stock_fixed_color(self):
        from preview_youzipet import load_catalog
        root = Path(self.scratch.name)
        parts = root / 'assets/parts'
        parts.mkdir(parents=True)
        Image.new('RGBA', (8, 4), 'white').save(parts / 'white.png')
        path = root / 'data/character_catalog.json'
        path.parent.mkdir()
        data = dict(skinIds=[], palettes=self.catalog['palettes'], items=[
            dict(id='l51', category='eyes', sprites=[]),
            dict(id='p52_062', category='eyeWhite', sprites=['white'], fixedColor=True),
            dict(id='other', category='eyeWhite', sprites=['white'], fixedColor=True)],
            sprites=[dict(id='white', itemId='p52_062', src='white.png', x=0, y=0, w=8, h=4)])
        path.write_text(json.dumps(data))
        catalog = load_catalog(root)
        outfit = dict(selected={'eyes': 'l51', 'eyeWhite': 'p52_062'}, colors={})
        write_outfit_bundle(root, catalog, outfit, root)
        original = (root / '0.rgba').read_bytes()
        outfit['colors']['eyeWhite'] = '#ff6600'
        write_outfit_bundle(root, catalog, outfit, root)
        dyed = (root / '0.rgba').read_bytes()
        self.assertNotEqual(original[:4], dyed[:4])
        self.assertEqual(original[3::4], dyed[3::4])
        self.assertTrue(catalog['items'][2]['fixedColor'])
        self.assertEqual(json.loads(path.read_text()), data)

    def test_incomplete_fang_pack_falls_back_without_rewriting_save_or_catalog(self):
        from preview_youzipet import load_catalog
        root = Path(self.scratch.name)
        parts = root / 'assets/parts'
        parts.mkdir(parents=True)
        path = root / 'data/character_catalog.json'
        path.parent.mkdir()
        ids = ['l56', 'p52_069']
        data = dict(skinIds=[], palettes=[], groups=[dict(key='mouth', ids=ids)],
                    items=[dict(id=k, category='mouth', sprites=[k]) for k in ids],
                    sprites=[dict(id='l56', itemId='l56', src='open.png', x=0, y=0, w=8, h=4)])
        image = Image.new('RGBA', (8, 4), 'red')
        image.save(parts / 'open.png')
        outfit = dict(selected={'mouth': 'l56'}, colors={}, fangEnabled=True)
        for missing in ('record', 'image'):
            with self.subTest(missing=missing):
                path.write_text(json.dumps(data))
                catalog = load_catalog(root)
                self.assertEqual(catalog['groups'][0]['ids'], ['l56'])
                self.assertEqual(outfit_layers(catalog, outfit)[0][0]['id'], 'l56')
                self.assertEqual(expression_layers(catalog, outfit)[0][0]['id'], 'l56')
                write_outfit_bundle(root, catalog, outfit, root)
                self.assertTrue(outfit['fangEnabled'])
                self.assertEqual(json.loads(path.read_text()), data)
            if missing == 'record':
                data['sprites'].append(dict(data['sprites'][0], id=ids[1], itemId=ids[1], src='fang.png'))
        image.save(parts / 'fang.png')
        restored = load_catalog(root)
        self.assertEqual(outfit_layers(restored, outfit)[0][0]['id'], ids[1])
        self.assertEqual(expression_layers(restored, outfit)[0][0]['id'], ids[1])

    def test_bundle_reuses_mouth_pixels_without_merging_roles(self):
        ids = ['l56', 'l58']
        catalog = dict(skinIds=[], palettes=[], items=[dict(id=k, category='mouth', sprites=[k])
                                                     for k in ids], sprites=[
            dict(id=k, itemId=k, src=k+'.png', x=0, y=0, w=4, h=4) for k in ids])
        loads = []
        def load(path):
            loads.append(path.stem)
            return Image.new('RGBA', (4, 4), (100 * len(loads), 10, 20, 255))
        root = self.path.parent
        look = dict(selected={'mouth': 'l56'}, colors={})
        for _ in range(2):
            loads.clear()
            write_outfit_bundle(root, catalog, look, root, load_rgba=load, tracked_mouth=True)
            self.assertEqual(loads, ['l56', 'l58'])
            records = (root / 'layers.txt').read_text().splitlines()
            pixels = {int(row.split()[-1]): (root / f'{i}.rgba').read_bytes()
                      for i, row in enumerate(records)}
            self.assertEqual(set(pixels), {2, 4, 14, 15})
            self.assertEqual(pixels[2], pixels[4])
            self.assertEqual(pixels[2], pixels[15])
            self.assertNotEqual(pixels[14], pixels[15])

    def test_fang_replaces_only_open_mouth_and_preserves_white_teeth(self):
        from preview_youzipet import tint_fang
        ids = ['l56', 'l57', 'l58', 'p52_069']
        catalog = dict(skinIds=[], palettes=[], sprites=[dict(id=k) for k in ids],
                       items=[dict(id=k, category='mouth', sprites=[k]) for k in ids])
        saved = parse_appearance(b'{"selected":{"mouth":"p52_069"}}', 'old')
        self.assertEqual(saved['selected']['mouth'], 'l58')
        self.assertTrue(saved['fangEnabled'])
        self.assertEqual(parse_appearance(appearance_payload(saved), 'old'), saved)
        self.assertEqual([(s['id'], role) for s, *_, role in expression_layers(catalog, saved)],
                         [('p52_069', 'open_mouth'), ('l57', 'wow_mouth')])
        for mouth, expected in zip(ids[:3], ['p52_069', 'l57', 'l58']):
            saved['selected']['mouth'] = mouth
            self.assertEqual(outfit_layers(catalog, saved)[0][0]['id'], expected)
        catalog['items'].pop()
        self.assertEqual(expression_layers(catalog, saved)[0][0]['id'], 'l56')
        image = Image.new('RGBA', (2, 1), (231, 240, 250, 122))
        image.putpixel((1, 0), (230, 240, 250, 123))
        tinted = tint_fang(image, (1, 0, 0))
        self.assertEqual(tinted.getpixel((0, 0)), (231, 240, 250, 122))
        self.assertEqual(tinted.getpixel((1, 0)), (230, 0, 0, 123))

    def test_fang_mask_checks_every_channel_independently_of_alpha(self):
        from preview_youzipet import shade_category, FANG_ID
        samples = [(r, g, b, a) for r in (230, 231, 255) for g in (230, 231, 255)
                   for b in (230, 231, 255) for a in (0, 1, 128, 255)]
        image = Image.new('RGBA', (len(samples), 1))
        image.putdata(samples)
        sprite = {'baseLum': 162}
        mouth = {'category': 'mouth'}
        plain = shade_category(image, sprite, mouth, (12, 34, 56))
        fang = shade_category(image, sprite, dict(mouth, id=FANG_ID), (12, 34, 56))
        for x, pixel in enumerate(samples):
            expected = pixel if min(pixel[:3]) > 230 else plain.getpixel((x, 0))
            self.assertEqual(fang.getpixel((x, 0)), expected)

    def test_import_dress_excludes_separates_but_retains_accessories_and_colors(self):
        selected = dict(dress='gown', top='shirt', bottom='pants', sleeves='cuffs', topAcc=['pin'])
        colors = dict(top=2, bottom=3, sleeves=4, dress=1)
        payload = json.dumps(dict(selected=selected, colors=colors)).encode()
        catalog = dict(items=[dict(id='gown', category='dress')],
                       groups=[dict(key='dress', ids=['gown'])])
        look = parse_appearance(payload, 'mixed', catalog=catalog)
        self.assertEqual(look['selected'], dict(selected, top='', bottom=''))
        self.assertEqual(look['colors'], colors)
        self.assertEqual(parse_appearance(appearance_payload(look), 'mixed', catalog=catalog), look)

    def test_import_unavailable_dress_does_not_displace_separates(self):
        selected = dict(dress='gown', top='shirt', bottom='pants')
        payload = json.dumps(dict(selected=selected)).encode()
        for catalog in (None, dict(items=[]), dict(items=[dict(id='gown', category='top')]),
                        dict(items=[dict(id='gown', category='dress')],
                             groups=[dict(key='dress', ids=['other'])])):
            with self.subTest(catalog=catalog):
                look = parse_appearance(payload, 'partial', catalog=catalog)
                self.assertEqual(look['selected'], selected)

    def test_legacy_eye_accessory_migrates_once(self):
        for prior, expected in [('a', ['a']), (['a', 'p57_064', 'b', 'c'], ['a', 'b'])]:
            data = {'selected': {'eyes': 'p57_064', 'faceAcc': prior}}
            loaded = parse_appearance(json.dumps(data).encode(), 'old')
            self.assertEqual(loaded['selected'], {'eyes': 'l51', 'faceAcc': expected + ['p57_064']})
            self.assertEqual(parse_appearance(appearance_payload(loaded), 'old'), loaded)

    def test_bundle_eye_details_share_base_blink_role_but_not_glint(self):
        root = Path(self.scratch.name)
        parts = root / 'assets/parts'
        parts.mkdir(parents=True)
        Image.new('RGBA', (8, 2), 'white').save(parts / 'pair.png')
        selected = {'eyes': 'l51', 'pupil': 'dot', 'eyeWhite': 'white', 'eyeHighlight': 'shine'}
        catalog = dict(skinIds=[], palettes=[], items=[], sprites=[])
        for category, key in selected.items():
            catalog['items'].append(dict(id=key, category=category, sprites=[key]))
            catalog['sprites'].append(dict(id=key, itemId=key, x=0, y=0, w=8, h=2,
                                           src='pair.png', bone='head'))
        write_outfit_bundle(root, catalog, {'selected': selected, 'colors': {}}, root)
        rows = (root / 'layers.txt').read_text().splitlines()
        self.assertEqual([row.split()[5:] for row in rows],
                         [['1', '1', '1']] * 6 + [['1', '1', '12']] * 2)

    def test_eye_details_follow_eye_type_without_losing_selection(self):
        details = {'pupil': ['dot'], 'eyeWhite': 'white', 'eyeHighlight': ['shine']}
        items = [dict(id='l51'), dict(id='p52_066'), dict(id='copy', sourceTemplate='p52_066'),
                 dict(id='normal', normalEyes=True), dict(id='l53'), dict(id='closed', closedEyes=True)]
        closed = ('closed', 'l54', 'l55', 'legacy_copy', 'closed_copy')
        items.extend([dict(id='l54'), dict(id='l55'), dict(id='legacy_copy', sourceTemplate='l55'),
                      dict(id='closed_copy', sourceTemplate='closed')])
        for item in items:
            item['category'] = 'eyes'
        items.extend([dict(id='dot', category='pupil'), dict(id='white', category='eyeWhite'),
                      dict(id='shine', category='eyeHighlight')])
        for item in items:
            item['sprites'] = [item['id']]
        catalog = dict(items=items, sprites=[dict(id=i['id']) for i in items], skinIds=[], palettes=[])
        outfit = {'selected': dict(details)}
        for eye in (*closed, 'l53', '', 'l51', 'p52_066', 'copy', 'normal'):
            outfit['selected']['eyes'] = eye
            visible = [layer[0]['id'] for layer in outfit_layers(catalog, outfit)]
            expected = [eye] if eye else []
            if eye not in (*closed, 'l53', ''):
                expected.extend(['dot', 'white'])
            if eye not in closed:
                expected.append('shine')
            self.assertEqual(visible, expected)
            self.assertEqual(outfit['selected'], dict(details, eyes=eye))

    def test_sleeves_and_cape_bracket_all_garment_sprites(self):
        rows = [('dress', 'dress', 55), ('shirt', 'top', 50), ('plain', 'sleeves', 58),
                ('copy', 'sleeves', 59)]
        items = [dict(id=k, category=c, order=z, sprites=[k]) for k, c, z in rows]
        items[1]['sprites'].extend(['low', 'high'])
        items[3]['sourceTemplate'] = 'l48'
        sprites = [dict(id=k, order=z) for k, _, z in rows]
        sprites.extend([dict(id='low', order=45), dict(id='high', order=57)])
        catalog = dict(items=items, sprites=sprites, palettes=[], skinIds=[], sourceLayerCount=120)
        for dress in ('', 'dress'):
            for sleeve, expected in [('plain', 44.00058), ('copy', 57.05)]:
                outfit = dict(selected=dict(sleeves=sleeve, dress=dress), colors={})
                ranks = {s['id']: z / 2 for s, _, _, z in outfit_layers(catalog, outfit)}
                self.assertAlmostEqual(ranks[sleeve], expected)
        self.assertEqual(manifest_role('sleeves', 'l48'), 'dynamic_accessory')
        self.assertEqual(manifest_role('sleeves', 'plain'), 'dynamic_sleeves')

    def test_garment_overlays_respect_dress_band_and_bow_templates(self):
        rows = [('dress', 'dress', 57), ('other', 'dress', 45), ('low', 'topAcc', 44),
                ('badge', 'topAcc', 52.75), ('bow', 'topAcc', 54), ('copy', 'topAcc', 55),
                ('n062', 'topAcc', 62), ('top', 'top', 56), ('p57_035', 'bottom', 50),
                ('hat', 'headwear', 112)]
        items = [dict(id=k, category=c, order=z, sprites=[k]) for k, c, z in rows]
        items[4]['label'] = '横带蝴蝶结'
        items[5]['sourceTemplate'] = 'bow'
        sprites = [dict(id=k, order=z) for k, _, z in rows]
        catalog = dict(items=items, sprites=sprites, palettes=[], skinIds=[])
        selected = dict(dress='dress', topAcc=['low', 'badge', 'copy', 'n062'])
        def ranks():
            layers = outfit_layers(catalog, dict(selected=selected, colors={}))
            return {s['id']: z / 2 for s, _, _, z in layers}

        z = ranks()
        self.assertEqual(z['low'], 44)
        self.assertAlmostEqual(z['badge'], 57.1075)
        self.assertAlmostEqual(z['copy'], 132.0571)
        self.assertAlmostEqual(z['n062'], 132.062)
        del selected['dress']
        selected.update(top='top', bottom='p57_035')
        z = ranks()
        self.assertEqual(z['badge'], 52.75)
        self.assertAlmostEqual(z['p57_035'], 56.20)

    def test_cape_and_headwear_follow_different_hair_anchors(self):
        rows = [('short', 'back', 14), ('long', 'back', 33), ('tail', 'ponytail', 24),
                ('copy', 'headwear', 18), ('u171_cape', 'topAcc', 12)]
        items = [dict(id=k, category=c, order=z, sprites=[k]) for k, c, z in rows]
        items[2]['sprites'].append('tip')
        items[3]['sourceTemplate'] = 'p66_016'
        sprites = [dict(id=k, order=z) for k, _, z in rows] + [dict(id='tip', order=82)]
        catalog = dict(items=items, sprites=sprites, palettes=[], skinIds=[])
        selected = dict(back='short', ponytail='tail', headwear=['copy'], topAcc=['u171_cape'])

        def ranks():
            layers = outfit_layers(catalog, dict(selected=selected, colors={}))
            return {s['id']: z / 2 for s, _, _, z in layers}

        self.assertAlmostEqual(ranks()['u171_cape'], 14.15)
        self.assertAlmostEqual(ranks()['copy'], 82.15)
        del selected['ponytail']
        self.assertAlmostEqual(ranks()['copy'], 18.15)
        del selected['back']
        self.assertAlmostEqual(ranks()['u171_cape'], 33.15)
        items[:] = [it for it in items if it['category'] != 'back']
        self.assertEqual(ranks()['u171_cape'], 12)

    def test_hair_details_clear_all_bangs_and_tuft_clears_headwear(self):
        rows = [('tuft', 8), ('sideHair', 81), ('front', 84), ('streak', 91),
                ('hairHighlight', 94), ('headwear', 115)]
        items = [dict(id=k, category=k, order=z, sprites=[k]) for k, z in rows]
        items.append(dict(id='other', category='front', order=85, sprites=['low', 'high']))
        sprites = [dict(id=k, order=z) for k, z in rows + [('low', 85), ('high', 101)]]
        catalog = dict(items=items, sprites=sprites, sourceLayerCount=120, palettes=[], skinIds=[])
        outfit = dict(selected={k: k for k, _ in rows}, colors={})
        ranks = {s['id']: z / 2 for s, _, _, z in outfit_layers(catalog, outfit)}
        self.assertAlmostEqual(ranks['streak'], 125.10101091, places=9)
        self.assertAlmostEqual(ranks['hairHighlight'], 125.10102094, places=9)
        self.assertGreater(ranks['tuft'], ranks['headwear'])
        sprites[3]['order'] = 103
        ranks = {s['id']: z / 2 for s, _, _, z in outfit_layers(catalog, outfit)}
        self.assertAlmostEqual(ranks['streak'], 125.103)

    def test_eye_ranks_survive_integer_manifest_with_expression_layers(self):
        parts = self.path.parent / 'assets/parts'
        parts.mkdir(parents=True)
        Image.new('RGBA', (2, 2), 'white').save(parts / 'part.png')
        rows = [('shine', 'eyeHighlight', 68), ('dot', 'pupil', 95),
                ('copy', 'pupil', 79.94), ('l51', 'eyes', 67), ('l55', 'eyes', 76),
                ('late', 'hat', 67.9), ('early', 'hat', 67.2)]
        items = [dict(id=k, category=c, order=z, sprites=[k]) for k, c, z in rows]
        items[2]['sourceTemplate'] = 'p66_072'
        sprites = [dict(id=k, itemId=k, order=z, src='part.png', x=0, y=0, w=2, h=2)
                   for k, _, z in rows]
        catalog = dict(items=items, sprites=sprites, palettes=[], skinIds=['late', 'early'])
        outfit = dict(selected=dict(eyes='l51', eyeHighlight='shine', pupil=['dot', 'copy']), colors={})
        layers = outfit_layers(catalog, outfit)
        self.assertEqual([s['id'] for s, *_ in sorted(layers, key=lambda row: row[3])],
                         ['l51', 'copy', 'dot', 'early', 'late', 'shine'])
        write_outfit_bundle(self.path.parent, catalog, outfit, self.path.parent)
        ranks = [int(line.split()[0]) for line in (self.path.parent / 'layers.txt').read_text().splitlines()]
        self.assertEqual(ranks, [6, 6, 2, 2, 1, 1, 0, 0, 4, 3, 5, 5])

    def test_bundle_shares_rank_setup_with_expression_overrides(self):
        import preview_youzipet as preview
        root = self.path.parent
        parts = root / 'assets/parts'
        parts.mkdir(parents=True)
        Image.new('RGBA', (4, 4), 'white').save(parts / 'part.png')
        for sprite in self.catalog['sprites']:
            sprite.update(src='part.png', x=0, y=0, w=4, h=4)
        outfit = dict(selected={'hat': 'hat'}, colors={}, layerOrder=['l55', 'hat', 'body'])
        with patch.object(preview, '_layer_ranks', wraps=preview._layer_ranks) as setup:
            write_outfit_bundle(root, self.catalog, outfit, root)
            self.assertEqual(setup.call_count, 1)
        rows = [line.split() for line in (root / 'layers.txt').read_text().splitlines()]
        self.assertEqual([int(row[0]) for row in rows[:4]], [2, 1, 0, 0])
        self.assertEqual([int(row[-1]) for row in rows[:4]], [0, 0, 3, 3])

    def test_explicit_item_order_skips_sprite_lookup_including_zero(self):
        from preview_youzipet import _foreground_rank
        from unittest.mock import Mock
        sprites = Mock(wraps={'sheet': {'order': 9}})
        _, order = _foreground_rank({'items': []}, sprites)
        self.assertEqual(order({'order': 0, 'sprites': ['sheet']}), 0)
        self.assertEqual(order({'order': '1.25', 'sprites': ['sheet']}), 1.25)
        sprites.get.assert_not_called()
        self.assertEqual(order({'sprites': ['sheet']}), 9)
        self.assertEqual(order({'sprites': []}), 0)

    def test_dress_rank_uses_equipped_items_and_skips_unused_floor(self):
        from preview_youzipet import _default_rank
        dress = dict(id='gown', category='dress', sprites=['sheet'])
        sleeve = dict(id='sleeve', category='sleeves')
        pin = dict(id='pin', category='topAcc')
        calls = []
        def order(item):
            calls.append(item['id'])
            return 10

        rank = _default_rank({'items': [dress, pin]}, {'selected': {}}, {},
                             [pin], float, order, [])
        self.assertEqual(rank(pin, 3), 6)
        self.assertEqual(calls, [])
        rank = _default_rank({'items': [dress, sleeve]}, {'selected': {'dress': 'gown'}},
                             {'sheet': {'order': 7}}, [dress, sleeve], float, order, [])
        self.assertEqual(rank(sleeve, 2), 13)

    def test_rank_scans_only_requested_anchors_once(self):
        from preview_youzipet import _default_rank
        calls = []
        items = [dict(id='hat', category='headwear'), dict(id='eye', category='eyes')]
        def order(item):
            calls.append(item['id'])
            return 10
        rank = _default_rank({'items': items}, {'selected': {}}, {}, [], float, order, [])
        self.assertEqual(rank(items[0], 3), 6)
        self.assertEqual(calls, [])
        tuft = dict(id='tuft', category='tuft')
        self.assertAlmostEqual(rank(tuft, 1), 22.0002)
        self.assertAlmostEqual(rank(tuft, 2), 22.0004)
        self.assertEqual(calls, ['hat'])

    def test_cross_slot_references_render_each_item_once_without_rewriting_save(self):
        data = {'selected': {'faceAcc': ['hat', 'body'], 'headwear': ['hat']}, 'colors': {}}
        before = json.dumps(data)
        layers = outfit_layers(self.catalog, data)
        self.assertEqual([sprite['id'] for sprite, *_ in layers], ['body', 'hat'])
        self.assertEqual(json.dumps(data), before)

    def test_android_stack_selection_json_round_trip_and_layer_order(self):
        data = {'selected': {'headwear': ['hat', 'bow']}, 'colors': {},
                'itemColors': {'hat': 1, 'bow': 2}}
        loaded = parse_appearance(json.dumps(data).encode(), 'stack.json')
        self.assertEqual(json.loads(appearance_payload(loaded)), data)
        self.catalog['items'].insert(
            1, {'id': 'bow', 'category': 'headwear', 'sprites': ['bow']})
        self.catalog['sprites'].insert(
            1, {'id': 'bow', 'order': 3, 'itemId': 'bow'})
        layers = outfit_layers(self.catalog, loaded)
        self.assertEqual([sprite['itemId'] for sprite, *_ in layers],
                         ['body', 'bow', 'hat'])

    def test_import_matches_godot_item_lookup_and_preserves_source(self):
        self.path.write_text(json.dumps({
            'selected': {'headwear': 'hat', 'dress': 'dress', 'sleeves': 'sleeve',
                         'obsolete': 'missing', 'shoes': '', 'skin': 'ignored'},
            'colors': {'skin': '#ff6600', 'hat': '1', 'dress': 'ff6600', 'sleeves': ''},
        }), encoding='utf-8-sig')
        before = self.path.read_bytes()
        layers = outfit_layers(self.catalog, load_appearance(self.path))
        self.assertEqual([s['id'] for s, *_ in layers], ['body', 'hat', 'dress', 'sleeve'])
        self.assertEqual([z for *_, z in layers], [2, 4, 6, 5])
        self.assertEqual(layers[1][1], layers[2][1])
        self.assertLess(layers[0][1][2], layers[1][1][2])
        self.assertIsNone(layers[3][1])
        self.assertEqual(tint_rgba(Image.new('RGBA', (1, 1), (255, 255, 255, 91)),
                                   layers[1][1]).getpixel((0, 0))[3], 91)
        self.assertEqual(self.path.read_bytes(), before)

    def test_android_optional_settings_round_trip_and_legacy_shape(self):
        settings = {
            'heterochromia': {'enabled': True, 'left': 7, 'right': 5},
            'pupilHeterochromia': {'enabled': True, 'left': 3, 'right': 8},
            'hairGradient': {'enabled': True, 'from': 0, 'to': 28, 'direction': 'tips'},
            'itemColors': {'hat': 1},
        }
        source = {'selected': {'front': 'hair'}, 'colors': {'front': 7},
                  **settings, 'thirdPartyOption': {'keptByAndroid': True}}
        loaded = parse_appearance(json.dumps(source).encode(), self.path.name)
        self.assertEqual({key: loaded[key] for key in settings}, settings)
        self.assertEqual(json.loads(appearance_payload(loaded)),
                         {key: value for key, value in source.items()
                          if key != 'thirdPartyOption'})
        save_appearance(self.path, loaded)
        self.assertEqual(json.loads(self.path.read_text(encoding='utf-8')),
                         {key: value for key, value in source.items()
                          if key != 'thirdPartyOption'})
        legacy = parse_appearance(b'{"selected":{"front":"hair"},"colors":{"front":7}}',
                                  'legacy.json')
        self.assertEqual(json.loads(appearance_payload(legacy)),
                         {'selected': {'front': 'hair'}, 'colors': {'front': 7}})

    def test_android_item_colors_are_baked_per_item_and_preserve_alpha(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        original = (80, 90, 100, 127)
        Image.new('RGBA', (2, 2), original).save(parts / 'hat.png')
        catalog = {
            'skinIds': [], 'canvas': [1525, 2048],
            'palettes': [{'color': ''}, {'color': '#ff0000'}],
            'items': [{'id': 'hat', 'category': 'headwear', 'sprites': ['hat-sprite']}],
            'sprites': [{'id': 'hat-sprite', 'itemId': 'hat', 'src': 'hat.png',
                         'x': 0, 'y': 0, 'w': 2, 'h': 2, 'order': 1, 'baseLum': 100}],
        }
        appearance = {'selected': {'headwear': 'hat'}, 'colors': {},
                      'itemColors': {'hat': 1}}
        colored = root / 'colored'
        colored.mkdir()
        write_outfit_bundle(root, catalog, appearance, colored)
        pixel = (colored / '0.rgba').read_bytes()[:4]
        self.assertNotEqual(pixel[:3], bytes(original[:3]))
        self.assertEqual(pixel[3], original[3])

        unchanged = root / 'unchanged'
        unchanged.mkdir()
        decimal = parse_appearance(appearance_payload(dict(appearance, itemColors={'hat': 1.0})), 'hat')
        write_outfit_bundle(root, catalog, decimal, unchanged)
        self.assertEqual((unchanged / '0.rgba').read_bytes()[:4], pixel)
        write_outfit_bundle(root, catalog, {**appearance, 'itemColors': {'hat': 0}}, unchanged)
        self.assertEqual((unchanged / '0.rgba').read_bytes()[:4], bytes(original))
        offsets = {'hat': {'x': '0.5', 'y': -0.25, 'rotation': 0, 'flip': False}}
        moved = parse_appearance(appearance_payload(dict(appearance, headwearOffsets=offsets)), 'hat')
        self.assertEqual(moved['headwearOffsets'], offsets)
        write_outfit_bundle(root, catalog, moved, unchanged)
        def position(directory):
            return list(map(float, (directory / 'layers.txt').read_text().split()[1:3]))
        x, y = position(colored)
        self.assertEqual(position(unchanged), [x + 39, y - 19.5])
        for name in ('root-pivot.txt', 'rig-scale.txt', '0.rgba'):
            self.assertEqual((colored / name).read_bytes(), (unchanged / name).read_bytes())

    def test_original_color_sprites_reuse_scaled_source_without_applying_tint(self):
        from preview_youzipet import render_sprite_rgba, resize_rgba
        catalog = dict(palettes=[{'color': ''}, {'color': '#ff0000'}])
        original = Image.new('RGBA', (12, 8), (64, 128, 192, 180))
        size = (3, 2)
        scaled = resize_rgba(original, size)
        for item, look in [
                (dict(id='l53', category='eyes'), {}),
                (dict(id='mask', category='faceAcc', fixedColor=True), {}),
                (dict(id='hat', category='headwear'), dict(itemColors={'hat': 0})),
                (dict(id='ear', category='humanEars'), dict(skinTone=0))]:
            with self.subTest(item=item['id']):
                args = ({}, item, look, catalog, (255, 0, 0), None, 'sprite', size)
                direct = render_sprite_rgba(*args, lambda key: original)
                self.assertEqual(direct.tobytes(), scaled.tobytes())
                load_scaled = Mock(return_value=scaled)
                cached = render_sprite_rgba(*args, lambda key: self.fail('unexpected native load'),
                                            load_scaled)
                load_scaled.assert_called_once_with('sprite', size)
                self.assertIs(cached, scaled)

    def test_item_colors_skip_fixed_items_and_heterochromic_pupils(self):
        palettes = [{'color': ''}, {'color': '#ff0000'}]
        fixed = {'id': 'hat', 'category': 'headwear', 'fixedColor': True}
        self.assertIsNone(_item_color_index(fixed, {'itemColors': {'hat': 1}}, palettes))
        pupil = {'id': 'pupil', 'category': 'pupil'}
        appearance = {'itemColors': {'pupil': 1},
                      'pupilHeterochromia': {'enabled': True, 'left': 1, 'right': 1}}
        self.assertIsNone(_item_color_index(pupil, appearance, palettes))
        for invalid in ('false', 1, [True]):
            appearance['pupilHeterochromia']['enabled'] = invalid
            self.assertEqual(_item_color_index(pupil, appearance, palettes), 1)

    def test_dual_cache_separates_identical_pixels_at_exact_canvas_midpoint(self):
        source = Image.new('RGBA', (4, 3), (100, 100, 100, 123))
        sprite = dict(x=48, w=8, baseLum=100)
        item = dict(id='l51', category='eyes')
        look = dict(heterochromia=dict(enabled=True, left=1, right=2))
        palettes = [dict(color=''), dict(color='#ff0000'), dict(color='#0000ff')]
        result = _heterochromia_rgba(source, sprite, item, look, palettes, 100)
        row = bytes((177, 8, 8, 123)) + bytes((8, 8, 177, 123)) * 3
        self.assertEqual(result.tobytes(), row * 3)

    def test_android_heterochromia_uses_native_canvas_and_preserves_alpha(self):
        palettes = [{'color': ''}] + [
            {'color': '#%02x%02x%02x' % (index * 9, index * 7, index * 5)}
            for index in range(1, 10)]
        sprite = {'id': 'eye', 'itemId': 'l51', 'x': 760, 'w': 5,
                  'baseLum': 100.0}
        item = {'id': 'l51', 'category': 'eyes', 'normalEyes': True}
        source = Image.new('RGBA', (5, 1))
        source.putdata([(100, 100, 100, 255), (100, 100, 100, 127),
                        (100, 100, 100, 255), (255, 255, 255, 255),
                        (0, 0, 0, 0)])
        appearance = {'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
        result = _heterochromia_rgba(source, sprite, item, appearance, palettes, 1525)
        self.assertIsNotNone(result)
        self.assertNotEqual(result.getpixel((0, 0))[:3], result.getpixel((4, 0))[:3])
        self.assertEqual(result.getpixel((1, 0))[3], 127)
        self.assertEqual(result.getpixel((3, 0)), (255, 255, 255, 255))
        self.assertEqual(result.getpixel((4, 0)), (0, 0, 0, 0))
        appearance['heterochromia']['left'] = 10 ** 400
        fallback = _heterochromia_rgba(source, sprite, item, appearance, palettes, 1525)
        self.assertEqual(fallback.tobytes(), result.tobytes())

    def test_ear_halves_use_template_pivots_and_shared_scaled_boundary(self):
        from preview_youzipet import ear_halves
        image = Image.frombytes('RGBA', (7, 2), bytes(range(56)))
        sprite = dict(x=760, y=480, w=5, h=100)
        item = dict(category='ears', sourceTemplate='base')
        for ref in (dict(id='p57_083'), dict(label='绵羊'), dict(name='小垂耳')):
            halves = list(ear_halves(image, sprite, item, {'base': ref}, 1525))
            self.assertEqual([(s, p.width, x, pivot, sign) for s, p, x, pivot, sign in halves],
                             [(0, 4, 0, (761.3, 496), -1), (1, 3, 4, (763.7, 496), -1)])
            restored = Image.new('RGBA', image.size)
            for _, pixels, x, _, _ in halves:
                restored.paste(pixels, (x, 0))
            self.assertEqual(restored.tobytes(), image.tobytes())
        sprite.update(x=800, y=479)
        right, = ear_halves(image, sprite, item, {'base': dict(label='折耳')}, 1525)
        self.assertEqual(right, (1, image, 0, (804.15, 567), -1))
        sprite.update(x=100)
        left, = ear_halves(image, sprite, item, {}, 1525)
        self.assertEqual(left, (0, image, 0, (100.85, 567), 1))
        self.assertFalse(list(ear_halves(image, sprite, dict(category='humanEars'), {}, 1525)))

    def test_original_gradient_skips_native_shading_but_still_masks_category_tint(self):
        from preview_youzipet import render_sprite_rgba
        sprite = dict(itemId='lock', x=0, y=0, w=2, h=2)
        item = dict(id='lock', category='sideHair')
        catalog = dict(sprites=[sprite], palettes=[{'color': ''}, {'color': '#ff0000'}])
        look = dict(selected={'sideHair': ['lock']}, colors={'sideHair': 1})
        source = Image.new('RGBA', (2, 2), (64, 128, 192, 180))
        tint = (1, .5, .5)
        native = Mock(return_value=source)
        scaled = Mock(return_value=source)

        def render():
            return render_sprite_rgba(sprite, item, look, catalog, tint, None,
                                      'lock.png', source.size, native, scaled)

        for direction in ('horizontal', 'vertical', 'tips'):
            look['hairGradient'] = {'enabled': True, 'from': 0, 'to': '0', 'direction': direction}
            self.assertIs(render(), source)
        native.assert_not_called()
        self.assertEqual(scaled.call_count, 3)
        look['hairGradient'].update(to=1, direction='vertical')
        self.assertNotEqual(render().tobytes(), source.tobytes())
        native.assert_called_once_with('lock.png')
        look['hairGradient']['to'] = 0
        look['selected'].clear()
        self.assertEqual(render().tobytes(), tint_rgba(source, tint).tobytes())

    def test_tips_gradient_changes_after_outfit_boundary_and_preserves_alpha(self):
        # Hair spans y=100..300. This sheet starts at 190 and advances 10
        # canvas units per raster row, so rows 0..2 share the start color.
        sprite = dict(itemId='lock', x=0, y=190, w=2, h=60)
        back = dict(itemId='back', x=0, y=100, w=2, h=200)
        look = dict(selected=dict(front='lock', back='back'),
                    hairGradient={'enabled': True, 'direction': 'tips', 'from': 1, 'to': 2})
        palettes = [dict(color=''), dict(color='#f02010'), dict(color='#1020f0')]
        image = Image.new('RGBA', (2, 6), (162, 162, 162, 255))
        for y in range(6):
            image.putpixel((1, y), (162, 162, 162, 0 if y == 1 else 77))
        result = _hair_gradient_rgba(image, sprite, dict(id='lock', category='front'),
                                     look, palettes, dict(sprites=[sprite, back]))
        colors = [result.getpixel((0, y))[:3] for y in range(6)]
        self.assertEqual(colors[:3], [colors[0]] * 3)
        self.assertEqual(len(set(colors[2:])), 4)
        self.assertEqual(result.getchannel('A').tobytes(), image.getchannel('A').tobytes())
        self.assertEqual(result.getpixel((1, 1)), image.getpixel((1, 1)))
        for y in (0, 2, 3, 4, 5):
            self.assertEqual(result.getpixel((1, y))[:3], colors[y])

    def test_android_hair_gradient_uses_native_pixels_directions_and_alpha(self):
        source = Image.new('RGBA', (2, 4), (100, 100, 100, 255))
        source.putpixel((1, 0), (100, 100, 100, 127))
        sprite = {'id': 'hair-sprite', 'itemId': 'hair', 'x': 10, 'y': 20,
                  'w': 2, 'h': 4}
        item = {'id': 'hair', 'category': 'front'}
        catalog = {'sprites': [sprite]}
        palettes = [{'color': ''}, {'color': '#ff0000'}, {'color': '#0000ff'}]
        selected = {'selected': {'front': 'hair'},
                    'hairGradient': {'enabled': True, 'from': 1, 'to': 2,
                                     'direction': 'vertical'}}
        vertical = _hair_gradient_rgba(source, sprite, item, selected, palettes, catalog)
        self.assertNotEqual(vertical.getpixel((0, 0))[:3], vertical.getpixel((0, 1))[:3])
        self.assertEqual(vertical.getpixel((1, 0))[3], 127)
        numeric = dict(selected, hairGradient={'enabled': True, 'from': '1.0', 'to': '2e0'})
        converted = _hair_gradient_rgba(source, sprite, item, numeric, palettes, catalog)
        self.assertEqual(converted.tobytes(), vertical.tobytes())
        for invalid in ([], {}, 'unknown'):
            gradient = dict(selected['hairGradient'], direction=invalid)
            result = _hair_gradient_rgba(source, sprite, item,
                                         dict(selected, hairGradient=gradient), palettes, catalog)
            self.assertEqual(result.tobytes(), vertical.tobytes())
        horizontal = _hair_gradient_rgba(
            source, sprite, item,
            {**selected, 'hairGradient': {**selected['hairGradient'],
                                         'direction': 'horizontal'}}, palettes, catalog)
        self.assertNotEqual(horizontal.getpixel((0, 0))[:3], horizontal.getpixel((1, 0))[:3])
        tips = _hair_gradient_rgba(
            source, sprite, item,
            {**selected, 'hairGradient': {**selected['hairGradient'],
                                         'direction': 'tips'}}, palettes, catalog)
        self.assertEqual(tips.getpixel((0, 0))[3], 255)
        self.assertNotEqual(tips.getpixel((0, 0))[:3], tips.getpixel((0, 3))[:3])

    def test_bundle_bakes_native_dual_colors_before_eye_pair_split(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        source = Image.new('RGBA', (5, 1))
        source.putdata([(100, 100, 100, 255)] * 5)
        source.save(parts / 'eye.png')
        catalog = {
            'skinIds': [], 'canvas': [1525, 2048],
            'palettes': [{'color': ''}] + [
                {'color': '#%02x%02x%02x' % (index * 9, index * 7, index * 5)}
                for index in range(1, 10)],
            'items': [{'id': 'l51', 'category': 'eyes', 'normalEyes': True,
                       'sprites': ['eye']}],
            'sprites': [{'id': 'eye', 'itemId': 'l51', 'src': 'eye.png',
                         'x': 760, 'y': 0, 'w': 5, 'h': 1, 'order': 1,
                         'baseLum': 100, 'bone': 'head'}],
        }
        appearance = {'selected': {'eyes': 'l51'}, 'colors': {'eyes': 8},
                      'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
        result_dir = root / 'bundle'
        result_dir.mkdir()
        count, layers = write_outfit_bundle(root, catalog, appearance, result_dir)
        self.assertEqual((count, layers), (2, 1))
        records = (result_dir / 'layers.txt').read_text().splitlines()
        self.assertEqual(len(records), 2)
        self.assertTrue(all(record.split()[5] == '1' for record in records))
        left_pixels = (result_dir / '0.rgba').read_bytes()
        right_pixels = (result_dir / '1.rgba').read_bytes()
        self.assertNotEqual(left_pixels[-4:-1], right_pixels[-4:-1])
        self.assertEqual(left_pixels[3], 255)
        self.assertEqual(right_pixels[3], 255)

    def test_eye_bundle_clips_at_canvas_midline_without_empty_halves(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        image = Image.new('RGBA', (212, 2))
        image.putdata([(x, y, 90, 255) for y in range(2) for x in range(212)])
        image.save(parts / 'glint.png')
        sprite = dict(id='glint', itemId='g', src='glint.png', y=0, w=212, h=2,
                      order=1, bone='head')
        catalog = dict(skinIds=[], palettes=[], sprites=[sprite], items=[
            dict(id='g', category='eyeHighlight', sprites=['glint'], fixedColor=True)])
        look = dict(selected={'eyeHighlight': ['g']}, colors={})
        for index, (x, widths) in enumerate([(590, [106, 106]), (590, [173, 39]),
                                               (300, [212]), (800, [212])]):
            if index:
                catalog['canvas'] = [1525, 2048]
            sprite['x'] = x
            bundle = root / str(index)
            bundle.mkdir()
            write_outfit_bundle(root, catalog, look, bundle)
            rows = [line.split() for line in (bundle / 'layers.txt').read_text().splitlines()]
            self.assertEqual([int(row[3]) for row in rows], widths)
            offset = 0
            for i, width in enumerate(widths):
                self.assertEqual((bundle / f'{i}.rgba').read_bytes(),
                                 image.crop((offset, 0, offset + width, 2)).tobytes())
                offset += width

    def test_bundle_preserves_l53_and_fixed_color_source_pixels(self):
        root = Path(self.scratch.name)
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        original = (120, 90, 60, 255)
        Image.new('RGBA', (4, 4), original).save(parts / 'eye.png')
        catalog = {
            'skinIds': [], 'canvas': [1525, 2048],
            'palettes': [{'color': ''}, {'color': '#ff0000'}],
            'items': [{'id': 'l53', 'category': 'eyes', 'sprites': ['eye'],
                       'fixedColor': False}],
            'sprites': [{'id': 'eye', 'itemId': 'l53', 'src': 'eye.png',
                         'x': 760, 'y': 500, 'w': 4, 'h': 4, 'order': 1,
                         'baseLum': 100, 'bone': 'head'}],
        }
        appearance = {'selected': {'eyes': 'l53'}, 'colors': {'eyes': 1},
                      'heterochromia': {'enabled': True, 'left': 1, 'right': 1}}
        bundle = root / 'l53-bundle'
        bundle.mkdir()
        write_outfit_bundle(root, catalog, appearance, bundle)
        self.assertEqual(set((bundle / '0.rgba').read_bytes()[i:i + 4]
                             for i in range(0, len((bundle / '0.rgba').read_bytes()), 4)),
                         {bytes(original)})
        catalog['items'][0] = {'id': 'l51', 'category': 'eyes',
                               'normalEyes': True, 'fixedColor': True,
                               'sprites': ['eye']}
        catalog['sprites'][0]['itemId'] = 'l51'
        appearance['selected']['eyes'] = 'l51'
        fixed = root / 'fixed-bundle'
        fixed.mkdir()
        write_outfit_bundle(root, catalog, appearance, fixed)
        pixels = (fixed / '0.rgba').read_bytes()
        self.assertEqual(set(pixels[i:i + 4] for i in range(0, len(pixels), 4)),
                         {bytes(original)})

    def test_pupil_dual_tint_has_no_bright_pixel_exclusion(self):
        palettes = [{'color': ''}] + [{'color': '#ff0000'} for _ in range(8)]
        sprite = {'id': 'pupil-sprite', 'itemId': 'pupil-item', 'x': 0,
                  'w': 1, 'baseLum': 0.0}
        item = {'id': 'pupil-item', 'category': 'pupil'}
        source = Image.new('RGBA', (1, 1), (255, 255, 255, 91))
        result = _heterochromia_rgba(source, sprite, item,
                                     {'pupilHeterochromia': {'enabled': True,
                                                             'left': 1, 'right': 2}},
                                     palettes, 1525)
        self.assertNotEqual(result.getpixel((0, 0))[:3], (255, 255, 255))
        self.assertEqual(result.getpixel((0, 0))[3], 91)

    def test_android_heterochromia_excludes_surprise_and_non_normal_eyes(self):
        palettes = [{'color': ''}] + [{'color': '#ff0000'} for _ in range(8)]
        setting = {'heterochromia': {'enabled': True, 'left': 1, 'right': 2}}
        source = Image.new('RGBA', (1, 1), (120, 120, 120, 255))
        for item_id, normal in (('l53', True), ('p52_066', False), ('l55', False)):
            sprite = {'id': 'sprite', 'itemId': item_id, 'x': 0, 'w': 1,
                      'baseLum': 120}
            item = {'id': item_id, 'category': 'eyes', 'normalEyes': normal}
            self.assertIsNone(_heterochromia_rgba(source, sprite, item, setting,
                                                  palettes, 1525))

    def test_heterochromia_changes_linux_appearance_identity(self):
        sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'youzipet-linux'))
        from wardrobe import appearance_key
        palettes = [{'color': ''}] + [{'color': '#%06x' % (i * 0x111111)} for i in range(1, 9)]
        left = {'selected': {'eyes': 'l51'}, 'colors': {},
                'heterochromia': {'enabled': True, 'left': 7, 'right': 5}}
        right = {**left, 'heterochromia': {'enabled': True, 'left': 5, 'right': 7}}
        self.assertNotEqual(appearance_key(left, palettes), appearance_key(right, palettes))
        self.assertEqual(appearance_key(left, palettes), appearance_key(
            {**left, 'heterochromia': {'enabled': True, 'left': '7', 'right': 5}}, palettes))
        pupil_left = {**left, 'pupilHeterochromia':
                      {'enabled': True, 'left': 3, 'right': 8}}
        pupil_right = {**pupil_left, 'pupilHeterochromia':
                       {'enabled': True, 'left': 8, 'right': 3}}
        self.assertNotEqual(appearance_key(pupil_left, palettes),
                            appearance_key(pupil_right, palettes))
        gradient = {**left, 'hairGradient':
                    {'enabled': True, 'from': 1, 'to': 8, 'direction': 'vertical'}}
        horizontal = {**gradient, 'hairGradient':
                      {'enabled': True, 'from': '1', 'to': 8, 'direction': 'horizontal'}}
        self.assertNotEqual(appearance_key(gradient, palettes),
                            appearance_key(horizontal, palettes))
        self.assertEqual(appearance_key(gradient, palettes), appearance_key(
            {**gradient, 'hairGradient': {'enabled': True, 'from': 1,
                                          'to': '8', 'direction': 'vertical'}}, palettes))

    def test_expression_overrides_use_original_face_items(self):
        variants = expression_layers(self.catalog, {'selected': {}, 'colors': {}})
        self.assertEqual([(sprite['id'], role) for sprite, _, _, _, role in variants],
                         [('smile', 'smile_eyes'), ('open', 'open_mouth'),
                          ('wow_eyes', 'wow_eyes'), ('wow_mouth', 'wow_mouth'),
                          ('closed_eyes', 'closed_eyes')])
        self.assertTrue(variants[0][2])
        self.assertFalse(variants[1][2])

    def test_dynamic_clothing_roles_match_original_paint_groups(self):
        cases = [
            ('sleeves', 'sleeve', 'dynamic_sleeves'),
            ('top', 'top', 'dynamic_clothes'),
            ('dress', 'dress', 'dynamic_clothes'),
            ('topAcc', 'accessory', 'dynamic_accessory'),
            ('hands', 'l28', 'dynamic_hands'),
            ('hands', 'l29', 'dynamic_hands'),
            ('eyeHighlight', 'glint', 'eye_highlight'),
            ('hat', 'hat', ''),
        ]
        for category, item_id, expected in cases:
            with self.subTest(category=category, item_id=item_id):
                self.assertEqual(manifest_role(category, item_id), expected)

    def test_empty_selection_is_not_replaced_with_default_preset(self):
        self.path.write_text('{"selected":{}}', encoding='utf-8')
        layers = outfit_layers(self.catalog, load_appearance(self.path))
        self.assertEqual([s['id'] for s, *_ in layers], ['body'])

    def test_unsavable_import_is_rejected_before_preview(self):
        for raw in (br'{"selected":{"hat":"\ud800"}}',
                    br'{"selected":{},"colors":{"hat":NaN}}',
                    br'{"selected":{},"itemColors":{"hat":1e999}}',
                    br'{"selected":{},"headwearOffsets":{"hat":{"x":-Infinity}}}'):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                parse_appearance(raw, 'bad')
        valid = parse_appearance(br'{"selected":{"hat":"\ud83c\udfa9"}}', 'ok')
        self.assertEqual(valid['selected']['hat'], '🎩')

    def test_deep_import_uses_normal_invalid_save_fallback(self):
        for method in ('loads', 'dumps'):
            with self.subTest(method=method), patch('json.' + method, side_effect=RecursionError):
                with self.assertRaisesRegex(ValueError, 'nesting'):
                    parse_appearance(b'{"selected":{}}', 'deep')

    def test_invalid_schema(self):
        for invalid in ('{', '[]', '{}', '{"selected":[]}',
                        '{"selected":{"hat":3}}', '{"selected":{},"colors":[]}'):
            with self.subTest(invalid=invalid):
                self.path.write_text(invalid, encoding='utf-8')
                with self.assertRaises(ValueError):
                    load_appearance(self.path)

    def test_startup_save_restore_override_and_corrupt_fallback(self):
        root = Path(self.scratch.name)
        (root / 'data').mkdir()
        parts = root / 'assets' / 'parts'
        parts.mkdir(parents=True)
        for sprite in self.catalog['sprites']:
            key = sprite['id']
            # The smile layer extends past the outfit but must not enlarge its hit box.
            sprite.update(x=-1 if key == 'smile' else 0, y=0, w=4, h=4, src=key + '.png')
            Image.new('RGBA', (4, 4), (200, 100, 90, 255)).save(parts / sprite['src'])
        self.catalog['items'].append({'id': 'l49', 'category': 'skin', 'sprites': ['face']})
        # The reference face need not be in the equipped outfit or affect its bounds.
        self.catalog['sprites'].append({'id': 'face', 'x': 1, 'y': 91, 'w': 4, 'h': 4})
        self.catalog['presets'] = [{'name': 'Default', 'selected': {}, 'colors': {}}]
        (root / 'data' / 'character_catalog.json').write_text(json.dumps(self.catalog))
        saved = root / 'config' / 'appearance.json'
        source = b'{"selected":{"headwear":"hat"},"colors":{"hat":"1"}}'
        self.path.write_bytes(source)

        def launch(*options):
            manifests = []
            errors = io.StringIO()
            def capture(argv):
                directory = Path(argv[1])
                manifests.append((directory / 'layers.txt').read_text())
                # Render framing includes the smile layer, so left=-1, scale=39,
                # origin=(46.5, 62). Interaction bounds only include equipped art.
                self.assertEqual(float((directory / 'rig-scale.txt').read_text()), 39.0)
                anchor = (directory / 'heart-anchor.txt').read_text().split()
                self.assertEqual(list(map(float, anchor)), [202.5, 101.0, 5070.0])
                bounds = (directory / 'interaction-bounds.txt').read_text().split()
                self.assertEqual(list(map(float, bounds)),
                                 [85.5, 62, 241.5, 218, -3385.5, 101, 3790.5, 7277])

            with patch('sys.argv', ['launch', str(root), *options]), redirect_stdout(io.StringIO()), redirect_stderr(errors):
                main(binary='not-run', appearance_path=saved, run=capture)
            return manifests[0], errors.getvalue()

        def trial(*options):
            snapshots = []

            def capture(_argv):
                path = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
                snapshots.append(json.loads(Path(path).read_bytes()) if path else None)

            previous = os.environ.get('YOUZIPET_TRIAL_APPEARANCE')
            with patch('sys.argv', ['launch', str(root), *options]), redirect_stdout(io.StringIO()):
                main(binary='not-run', appearance_path=saved, run=capture)
            self.assertEqual(os.environ.get('YOUZIPET_TRIAL_APPEARANCE'), previous)
            return snapshots[0]

        default, _ = launch()
        self.assertIsNone(trial())
        trial_snapshot = trial('--appearance', str(self.path))
        self.assertEqual(trial_snapshot['selected']['headwear'], 'hat')
        self.assertTrue(any(line.endswith(' 3') for line in default.splitlines()))
        self.assertTrue(any(line.endswith(' 4') for line in default.splitlines()))
        self.assertFalse(saved.exists())
        imported, _ = launch('--appearance', str(self.path), '--save-appearance')
        self.assertNotEqual(imported, default)
        self.assertEqual(self.path.read_bytes(), source)
        self.assertEqual(launch()[0], imported)
        saved_bytes = saved.read_bytes()
        self.assertEqual(launch('--preset', 'Default')[0], default)
        self.assertEqual(saved.read_bytes(), saved_bytes)
        self.path.write_text('{')
        with self.assertRaises(SystemExit):
            launch('--appearance', str(self.path), '--save-appearance')
        self.assertEqual(saved.read_bytes(), saved_bytes)
        saved.write_text('{')
        fallback, warning = launch()
        self.assertEqual(fallback, default)
        self.assertIn('using the default preset', warning)
        self.assertEqual(saved.read_text(), '{')

        bundle = root / 'prepared-bundle'
        with patch('sys.argv', ['launch', str(root), '--prepare-only', '--output-dir', str(bundle)]), redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            main(binary='not-run', appearance_path=saved,
                 run=lambda _command: self.fail('prepare-only launched the renderer'))
        self.assertTrue((bundle / 'layers.txt').is_file())
        self.assertTrue((bundle / 'rig-scale.txt').is_file())
        self.assertTrue(list(bundle.glob('*.rgba')))
        self.assertFalse((bundle / 'saved.json').exists())

        # A save racing with preparation must not relabel the old pixels as the new outfit.
        from preview_youzipet import write_outfit_bundle
        self.path.write_bytes(source)
        replacement = b'{"selected":{},"colors":{}}'
        snapshot_bundle = root / 'snapshot-bundle'

        def save_during_preparation(*args, **kwargs):
            self.path.write_bytes(replacement)
            return write_outfit_bundle(*args, **kwargs)

        with patch('sys.argv', ['launch', str(root), '--prepare-only', '--output-dir',
                                str(snapshot_bundle), '--appearance', str(self.path)]), \
                patch('preview_youzipet.write_outfit_bundle', side_effect=save_during_preparation), \
                redirect_stdout(io.StringIO()):
            main(run=lambda _command: self.fail('prepare-only launched the renderer'))
        self.assertEqual((snapshot_bundle / 'saved.json').read_bytes(), source)
        self.assertEqual((snapshot_bundle / 'layers.txt').read_text(), imported)
        self.assertEqual(self.path.read_bytes(), replacement)
