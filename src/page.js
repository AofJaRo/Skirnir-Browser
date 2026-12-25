// ฟังก์ชันที่รันในหน้าเว็บ ฝังเข้าไปใน exe ตอน build
(() => {
  const visible = (el) => el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  const INTERACTIVE = 'button,a,input,textarea,select,[role=button],[role=link],[role=tab],[role=option],[role=menuitem],[role=checkbox],[role=radio],li,td,label';

  // เดินทะลุ shadow root แบบ open (web component) ทั้งตอนค้นหาและตอนเช็กว่าอะไรบังอะไร
  function deep(root, out = []) {
    for (const el of root.querySelectorAll('*')) {
      out.push(el);
      if (el.shadowRoot) deep(el.shadowRoot, out);
    }
    return out;
  }
  const up = (n) => n.assignedSlot ?? n.parentNode ?? n.host;
  const within = (outer, n) => {
    for (; n; n = up(n)) if (n === outer) return true;
    return false;
  };
  const closestDeep = (el, selector) => {
    for (let n = el; n; n = up(n)) if (n.matches?.(selector)) return n;
    return null;
  };
  /** ข้อความตามที่แสดงจริง รวมสิ่งที่ส่งเข้า slot ซึ่ง innerText ของปุ่มใน shadow มองไม่เห็น */
  function flatText(node, glue) {
    if (node.nodeType === 3) return node.data;
    if ((node.nodeType !== 1 && node.nodeType !== 11) || node.matches?.('style,script')) return '';
    const assigned = node.localName === 'slot' ? node.assignedNodes({ flatten: true }) : [];
    const children = assigned.length ? assigned : (node.shadowRoot ?? node).childNodes;
    return [...children].map((child) => flatText(child, glue)).join(glue).trim();
  }
  const hasShadowParts = (el) => !!el.shadowRoot || [...el.querySelectorAll('*')].some((e) => e.shadowRoot || e.localName === 'slot');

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

  /** hidden = ยอมรับช่องเลือกไฟล์ที่ซ่อนอยู่ (เว็บส่วนใหญ่ซ่อนไว้หลังปุ่ม) */
  function find(kind, query, hidden) {
    if (kind === 'ui5') return ui5Controls(query);
    const all = () => deep(document.body);
    if (kind === 'text') {
      const inner = (el) => [...el.children, ...(el.shadowRoot?.children ?? [])];
      const hits = all().filter((el) => visible(el) && el.innerText?.trim() === query
        && !inner(el).some((child) => child.innerText?.trim() === query));
      return [...new Set(hits.map((el) => closestDeep(el, INTERACTIVE) ?? el))];
    }
    if (kind === 'label') {
      const named = (el) => [el.getAttribute('aria-label'), el.getAttribute('placeholder'),
        ...[...(el.labels ?? [])].map((l) => l.innerText),
        ...(el.getAttribute('aria-labelledby') ?? '').split(' ').map((id) => el.getRootNode().getElementById(id)?.innerText)];
      return all().filter((el) => el.matches('input,textarea,select,button,[role],[contenteditable]')
        && (visible(el) || (hidden && el.type === 'file'))
        && named(el).some((n) => n?.trim().replace(/\s*[:*]$/, '') === query));
    }
    const roots = [document, ...deep(document).map((el) => el.shadowRoot).filter(Boolean)];
    return roots.flatMap((root) => [...root.querySelectorAll(query)]).filter((el) => hidden || visible(el));
  }

  /** ข้อความที่ใช้ตัดสินว่าปุ่มนี้เปลี่ยนข้อมูลหรือไม่ */
  function labelOf(el) {
    const target = closestDeep(el, 'button,a,[role=button],[role=menuitem],input[type=submit],input[type=button]') ?? el;
    const byId = (target.getAttribute('aria-labelledby') ?? '').split(' ')
      .map((id) => target.getRootNode().getElementById?.(id)?.textContent ?? '');
    const isField = target.matches('input,textarea,select');
    // สองแบบ: เว้นวรรคกันคำติดกัน และไม่เว้นสำหรับคำที่ถูกตัดเป็นหลาย element เช่น <u>D</u>elete
    const parts = !isField && hasShadowParts(target) ? [...new Set([flatText(target, ' '), flatText(target, '')])] : [];
    const own = !isField ? target.innerText : ['submit', 'button'].includes(target.type) ? target.value : '';
    return [target.getAttribute('aria-label'), target.getAttribute('title'), own, ...parts, ...byId].filter(Boolean).join(' ');
  }

  /** เลื่อนเข้าจอแล้วเช็กว่ากดได้จริง */
  function probe(el) {
    el.scrollIntoView({ block: 'center', inline: 'center' });
    if (!visible(el)) return { error: 'element is not visible' };
    if (closestDeep(el, '[disabled],[aria-disabled="true"]')) return { error: 'element is disabled' };
    const r = el.getBoundingClientRect();
    const [x, y] = [r.x + r.width / 2, r.y + r.height / 2];
    let hit = document.elementFromPoint(x, y);
    // document เห็นแค่ตัว host ต้องถามต่อใน shadow root ทีละชั้น
    for (let inner; (inner = hit?.shadowRoot?.elementFromPoint(x, y)) && inner !== hit;) hit = inner;
    const inLabel = hit && [...(el.labels ?? [])].some((l) => within(l, hit));
    if (!hit || !(within(el, hit) || inLabel)) {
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
    const button = closestDeep(el, 'button,a,[role=button],[role=menuitem],input[type=submit],input[type=button],input[type=image]');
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
    const inside = !!node && (within(el, node) || [...(el.labels ?? [])].some((l) => within(l, node)));
    return { inside, label: node ? labelOf(node) : '' };
  }

  function focusForTyping(el) {
    const fields = 'input,textarea,[contenteditable]';
    const input = el.matches(fields) ? el : el.querySelector(fields) ?? el.shadowRoot?.querySelector(fields);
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

  /** ช่องเลือกไฟล์ที่ element นี้หมายถึง: ตัวมันเอง, label ของมัน หรือช่องที่อยู่ข้างใน */
  function fileInput(el) {
    const file = 'input[type=file]';
    if (el.matches(file)) return el;
    if (el.control?.type === 'file') return el.control;
    const inside = [...deep(el), ...(el.shadowRoot ? deep(el.shadowRoot) : [])].filter((e) => e.matches(file));
    return inside.length === 1 ? inside[0] : null;
  }

  const multiple = (el) => el.multiple;

  /** ข้อความบนหน้า รวมที่อยู่ใน shadow root ซึ่ง body.innerText ไม่รวมให้ */
  function shownText(node) {
    if (node.nodeType === 3) {
      const range = document.createRange();
      range.selectNodeContents(node);
      return range.getClientRects().length ? node.data.trim() : '';
    }
    if (node.nodeType !== 1 || node.matches('style,script,template')) return '';
    // กล่อง display: contents ไม่มีกรอบของตัวเอง ต้องถามลูกทีละตัว
    if (getComputedStyle(node).display === 'contents') return [...node.childNodes].map(shownText).join(' ');
    return visible(node) ? node.innerText : '';
  }

  function pageText() {
    const shadow = deep(document).flatMap((el) => [...(el.shadowRoot?.childNodes ?? [])]).map(shownText);
    return [document.body.innerText, ...shadow.filter(Boolean)].join('\n');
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

  return { find, labelOf, probe, focusedLabel, reaches, focusForTyping, choose, fileInput, multiple, pageText, busy, messages };
})()
