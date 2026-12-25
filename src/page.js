// ฟังก์ชันที่รันในหน้าเว็บ ฝังเข้าไปใน exe ตอน build
(() => {
  const visible = (el) => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  const INTERACTIVE = 'button,a,input,textarea,select,[role=button],[role=link],[role=tab],[role=option],[role=menuitem],[role=checkbox],[role=radio],li,td,label';

  function ui5Controls(selector) {
    const match = selector.match(/^([\w.*]+)((?:\[\w+=[^\]]*\])*)$/);
    if (!match) throw new Error('bad ui5 selector (example: ui5=Button[text=Save])');
    const req = window.sap?.ui?.require;
    if (!req) return [];
    const registry = req('sap/ui/core/ElementRegistry') ?? req('sap/ui/core/Element')?.registry
      ?? window.sap.ui.core?.Element?.registry;
    if (!registry) return [];
    const labels = req('sap/ui/core/LabelEnablement');
    const labelsOf = (c) => (labels?.getReferencingLabels(c) ?? []).map((id) => registry.get(id)?.getText?.() ?? '');
    const read = (c, name) => c['get' + name[0].toUpperCase() + name.slice(1)]?.call(c);
    const props = [...match[2].matchAll(/\[(\w+)=([^\]]*)\]/g)].map(([, k, v]) => [k, v.replace(/^["']|["']$/g, '')]);
    return registry.filter((c) => {
      const full = c.getMetadata().getName();
      if (match[1] !== '*' && full !== match[1] && !full.endsWith('.' + match[1])) return false;
      return props.every(([k, v]) => {
        if (k === 'id') return c.getId() === v || c.getId().endsWith('--' + v);
        if (k === 'label') return labelsOf(c).includes(v);
        return String(read(c, k)) === v;
      });
    }).map((c) => c.getDomRef()).filter((dom) => dom && visible(dom));
  }

  function find(kind, query) {
    if (kind === 'ui5') return ui5Controls(query);
    const all = () => [...document.querySelectorAll('body *')];
    if (kind === 'text') {
      const hits = all().filter((el) => visible(el) && el.innerText?.trim() === query
        && ![...el.children].some((child) => child.innerText?.trim() === query));
      return [...new Set(hits.map((el) => el.closest(INTERACTIVE) ?? el))];
    }
    if (kind === 'label') {
      const named = (el) => [el.getAttribute('aria-label'), el.getAttribute('placeholder'),
        ...[...(el.labels ?? [])].map((l) => l.innerText),
        ...(el.getAttribute('aria-labelledby') ?? '').split(' ').map((id) => document.getElementById(id)?.innerText)];
      return all().filter((el) => el.matches('input,textarea,select,button,[role],[contenteditable]')
        && visible(el) && named(el).some((n) => n?.trim().replace(/\s*[:*]$/, '') === query));
    }
    return [...document.querySelectorAll(query)].filter(visible);
  }

  /** ข้อความที่ใช้ตัดสินว่าปุ่มนี้เปลี่ยนข้อมูลหรือไม่ */
  function labelOf(el) {
    const target = el.closest('button,a,[role=button],[role=menuitem],input[type=submit],input[type=button]') ?? el;
    const byId = (target.getAttribute('aria-labelledby') ?? '').split(' ')
      .map((id) => document.getElementById(id)?.textContent ?? '');
    const isField = target.matches('input,textarea,select');
    const own = !isField ? target.innerText : ['submit', 'button'].includes(target.type) ? target.value : '';
    return [target.getAttribute('aria-label'), target.getAttribute('title'), own, ...byId].filter(Boolean).join(' ');
  }

  /** เลื่อนเข้าจอแล้วเช็กว่ากดได้จริง */
  function probe(el) {
    el.scrollIntoView({ block: 'center', inline: 'center' });
    if (!visible(el)) return { error: 'element is not visible' };
    if (el.closest('[disabled],[aria-disabled="true"]')) return { error: 'element is disabled' };
    const r = el.getBoundingClientRect();
    const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    const inLabel = hit && [...(el.labels ?? [])].some((l) => l.contains(hit));
    if (!hit || !(el.contains(hit) || inLabel)) {
      return { error: 'covered by ' + (hit ? `<${hit.tagName.toLowerCase()} id="${hit.id}" class="${hit.className}">` : 'nothing (off screen)') };
    }
    return { label: labelOf(el) };
  }

  /** ข้อความของปุ่มที่ Enter / Space จะกด  คืน null ถ้า focus ไม่ได้อยู่ใน frame นี้ */
  function focusedLabel(key) {
    if (!document.hasFocus()) return null;
    let el = document.activeElement;
    while (el?.shadowRoot?.activeElement) el = el.shadowRoot.activeElement;
    if (!el || el.matches('iframe,frame')) return null;
    const button = el.closest('button,a,[role=button],[role=menuitem],input[type=submit],input[type=button],input[type=image]');
    if (button) return labelOf(button);
    // Enter ในช่องกรอกของ form จะกดปุ่ม submit ตัวแรก
    if (key === 'Enter' && el.matches('input') && el.form) {
      const submit = [...el.form.elements].find((e) => e.matches('button:not([type=button]):not([type=reset]),input[type=submit],input[type=image]'));
      if (submit) return labelOf(submit);
    }
    return '';
  }

  /** this = element ที่สั่งกด, hit = element ที่อยู่ตรงพิกัดจริง */
  function reaches(el, hit) {
    const node = hit.nodeType === 1 ? hit : hit.parentElement;
    const inside = !!node && (el.contains(node) || [...(el.labels ?? [])].some((l) => l.contains(node)));
    return { inside, label: node ? labelOf(node) : '' };
  }

  function focusForTyping(el) {
    const input = el.matches('input,textarea,[contenteditable]') ? el : el.querySelector('input,textarea,[contenteditable]');
    if (!input) return 'element is not a text field';
    if (input.disabled || input.readOnly) return 'field is disabled or read-only';
    input.focus();
    if (input.select) input.select();
    else getSelection().selectAllChildren(input);
    return '';
  }

  function choose(el, value) {
    const select = el.matches('select') ? el : el.querySelector('select');
    if (!select) return 'not a native <select>. For UI5 Select/ComboBox: click it, then click the item';
    const option = [...select.options].find((o) => o.value === value || o.text.trim() === value);
    if (!option) return 'no such option: ' + [...select.options].map((o) => o.text.trim()).join(' | ');
    select.value = option.value;
    select.dispatchEvent(new Event('input', { bubbles: true }));
    select.dispatchEvent(new Event('change', { bubbles: true }));
    return '';
  }

  function busy() {
    // ไม่นับ .sapUiBLy เพราะเป็นฉากหลังของ popup / dialog ทุกตัว ไม่ได้แปลว่ากำลังโหลด
    const selector = '.sapUiLocalBusyIndicator,.sapMBusyDialog,#sapUiBusyIndicator,[aria-busy="true"]';
    return [...document.querySelectorAll(selector)].some(visible);
  }

  /** error / warning จาก MessageManager ของ UI5 และกล่องข้อความบนจอ */
  function messages() {
    const req = window.sap?.ui?.require;
    const model = req?.('sap/ui/core/Messaging')?.getMessageModel()
      ?? window.sap?.ui?.getCore?.().getMessageManager?.().getMessageModel();
    const out = (model?.getData() ?? []).map((m) => `[${m.type}] ${m.message}`);
    for (const el of document.querySelectorAll('.sapMMessageToast,.sapMMessageBox,.sapMMsgStrip,.sapMMessageDialog,[role=alert]')) {
      if (visible(el) && el.innerText.trim()) out.push(`[screen] ${el.innerText.trim().replace(/\s+/g, ' ')}`);
    }
    return [...new Set(out)];
  }

  return { find, labelOf, probe, focusedLabel, reaches, focusForTyping, choose, busy, messages };
})()
