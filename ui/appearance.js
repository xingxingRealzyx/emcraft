// Boot before the workbench to avoid a light first frame in dark sessions.
// The desktop injects its own profile. Browser previews are local to this app.
;(() => {
  'use strict'
  const root = document.documentElement
  const app = document.title.toLowerCase()
  const key = app + '.appearance.v1'
  const system = window.matchMedia('(prefers-color-scheme: dark)')
  const native = window.craftPreferences != null
  function restore() {
    if (native) return window.craftPreferences
    try {
      return JSON.parse(localStorage.getItem(key))
    } catch {
      return null
    }
  }
  const stored = restore()
  const profile = {
    theme: ['light', 'dark', 'system'].includes(stored?.theme) ? stored.theme : 'system',
    language: stored?.language === 'en' ? 'en' : 'zh',
  }
  let dialog,
    trigger,
    temporary = false
  const label = (zh, en) => (profile.language === 'en' ? en : zh)
  function apply(notify) {
    root.dataset.theme =
      profile.theme === 'system' ? (system.matches ? 'dark' : 'light') : profile.theme
    root.lang = profile.language === 'en' ? 'en' : 'zh-CN'
    if (dialog) render()
    if (notify) {
      window.dispatchEvent(
        new CustomEvent('appearancechange', {
          detail: { ...profile, resolved: root.dataset.theme },
        }),
      )
    }
  }
  apply(false)
  system.addEventListener('change', () => {
    if (profile.theme === 'system') apply(true)
  })
  function save() {
    temporary = false
    try {
      const text = JSON.stringify(profile)
      if (native) {
        window.webkit.messageHandlers[app].postMessage({ action: 'appearance', text })
        window.craftPreferences = { ...profile }
      } else {
        localStorage.setItem(key, text)
      }
    } catch {
      temporary = true
    }
    apply(true)
  }
  function render() {
    const title = label('外观与语言', 'Appearance & Language')
    trigger.title = title + '  ⌘,'
    trigger.setAttribute('aria-label', title)
    document.getElementById('appearanceTitle').textContent = title
    document.getElementById('appearanceClose').setAttribute('aria-label', label('关闭', 'Close'))
    document.getElementById('appearanceTheme').textContent = label('外观', 'Theme')
    document.getElementById('appearanceLanguage').textContent = label('界面语言', 'Language')
    const themes = {
      light: label('浅色', 'Light'),
      dark: label('深色', 'Dark'),
      system: label('跟随系统', 'System'),
    }
    for (const button of dialog.querySelectorAll('[data-appearance-theme]')) {
      const choice = button.dataset.appearanceTheme
      button.querySelector('b').textContent = themes[choice]
      button.setAttribute('aria-pressed', String(choice === profile.theme))
    }
    for (const button of dialog.querySelectorAll('[data-appearance-language]')) {
      button.setAttribute(
        'aria-pressed',
        String(button.dataset.appearanceLanguage === profile.language),
      )
    }
    document.getElementById('appearanceNote').textContent = temporary
      ? label(
          '无法保存偏好，本次会话仍可使用。',
          'Unable to save preferences. Changes apply to this session.',
        )
      : label('切换语言不会更改工程数据或单位。', 'Project data and units stay unchanged.')
  }
  document.addEventListener('DOMContentLoaded', () => {
    trigger = document.getElementById('appearanceOpen')
    trigger.innerHTML =
      '<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M3 7h3m6 0h9M3 17h9m6 0h3"/><circle cx="9" cy="7" r="3"/><circle cx="15" cy="17" r="3"/></svg>'
    dialog = document.createElement('dialog')
    dialog.id = 'appearanceDialog'
    dialog.setAttribute('aria-labelledby', 'appearanceTitle')
    dialog.innerHTML = `
      <div class="appearance-heading">
        <strong id="appearanceTitle"></strong>
        <button id="appearanceClose" type="button"><svg aria-hidden="true" viewBox="0 0 24 24" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M5 5l14 14M5 19L19 5"/></svg></button>
      </div>
      <div class="appearance-content">
        <div id="appearanceTheme"></div>
        <div class="appearance-cards" role="group" aria-labelledby="appearanceTheme">
          ${['light', 'dark', 'system']
            .map(
              (choice) => `
            <button type="button" data-appearance-theme="${choice}">
              <span class="appearance-mini" aria-hidden="true"><i></i><i></i><i></i></span>
              <b></b>
              <svg aria-hidden="true" viewBox="0 0 16 16"><circle cx="8" cy="8" r="8" fill="currentColor"/><path d="M4 8l2.6 2.7L12 5.2" fill="none" stroke="var(--panel)" stroke-width="1.7"/></svg>
            </button>`,
            )
            .join('')}
        </div>
        <div id="appearanceLanguage"></div>
        <div class="appearance-languages" role="group" aria-labelledby="appearanceLanguage">
          <button type="button" data-appearance-language="zh" lang="zh-CN">简体中文</button>
          <button type="button" data-appearance-language="en" lang="en">English</button>
        </div>
        <div id="appearanceNote" aria-live="polite"></div>
      </div>`
    document.body.append(dialog)
    render()
    window.openCraftAppearance = () => {
      if (dialog.open) return
      dialog.showModal()
      dialog.querySelector('[data-appearance-theme][aria-pressed="true"]').focus()
    }
    trigger.addEventListener('click', window.openCraftAppearance)
    document.getElementById('appearanceClose').onclick = () => dialog.close()
    dialog.addEventListener('click', (event) => {
      const choice = event.target.closest('button')?.dataset
      if (choice?.appearanceTheme) profile.theme = choice.appearanceTheme
      else if (choice?.appearanceLanguage) profile.language = choice.appearanceLanguage
      else return
      save()
    })
    // A native menu accelerator owns Cmd+, on macOS.
    if (!native)
      document.addEventListener('keydown', (event) => {
        if ((event.metaKey || event.ctrlKey) && event.key === ',') {
          event.preventDefault()
          window.openCraftAppearance()
        }
      })
  })
})()
