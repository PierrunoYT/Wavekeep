<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { theme, type AppSettings } from '$lib/stores';
  import { isSafeThemeColor } from '$lib/themeColors';
  import { _ } from 'svelte-i18n';
  
  interface ThemeColors {
    'bg-darkest': string;
    'bg-dark': string;
    'bg-surface': string;
    'bg-elevated': string;
    'bg-hover': string;
    accent: string;
    'accent-hover': string;
    'accent-dim': string;
    'text-primary': string;
    'text-secondary': string;
    'text-tertiary': string;
    success: string;
    error: string;
    warning: string;
    border: string;
  }
  
  interface CustomTheme {
    name: string;
    author?: string;
    description?: string;
    version: string;
    colors: ThemeColors;
  }
  
  let customThemes = $state<string[]>([]);
  let selectedTheme = $state<string | null>(null);
  let themeDetails = $state<Map<string, CustomTheme>>(new Map());
  let loading = $state(false);
  let statusMsg = $state('');
  let statusType = $state<'success' | 'error' | 'info'>('info');
  let showExportModal = $state(false);
  let exportName = $state('');
  let exportAuthor = $state('');
  let exportDescription = $state('');
  let exportAsLight = $state(false);
  
  onMount(async () => {
    await Promise.all([
      loadCustomThemes(),
      loadCurrentTheme()
    ]);
  });

  // Switching to a built-in theme elsewhere in Settings deselects the custom
  // card, so it no longer shows "Active" (and deleting it won't reset to Dark).
  $effect(() => {
    return theme.subscribe(value => {
      if (value !== 'custom') selectedTheme = null;
    });
  });
  
  async function loadCustomThemes(): Promise<void> {
    try {
      customThemes = await invoke<string[]>('list_custom_themes');
      await loadAllThemeDetails();
    } catch (err) {
      console.error('Failed to load custom themes:', err);
    }
  }

  async function loadAllThemeDetails(): Promise<void> {
    const newDetails = new Map<string, CustomTheme>();
    await Promise.all(
      customThemes.map(async (themeName) => {
        try {
          const theme = await invoke<CustomTheme>('load_custom_theme', { themeName });
          newDetails.set(themeName, theme);
        } catch (err) {
          console.error(`Failed to load theme ${themeName}:`, err);
        }
      })
    );
    themeDetails = newDetails;
  }
  
  async function loadCurrentTheme(): Promise<void> {
    try {
      const settings = await invoke<AppSettings>('get_settings');
      if (settings.custom_theme) {
        selectedTheme = settings.custom_theme;
      }
    } catch (err) {
      console.error('Failed to load current theme:', err);
    }
  }
  
  const CSS_VARIABLES = [
    '--bg-darkest', '--bg-dark', '--bg-surface', '--bg-elevated', '--bg-hover',
    '--accent', '--accent-hover', '--accent-dim',
    '--text-primary', '--text-secondary', '--text-tertiary',
    '--success', '--error', '--warning', '--border'
  ] as const;

  function applyThemeColors(colors: ThemeColors): void {
    const root = document.documentElement;
    clearThemeColors();
    CSS_VARIABLES.forEach(variable => {
      const value = colors[variable.slice(2) as keyof ThemeColors];
      if (isSafeThemeColor(value)) {
        root.style.setProperty(variable, value);
      } else if (value) {
        console.warn(`Ignored invalid custom theme color for ${variable}`);
      }
    });
    root.classList.remove('light');
  }

  function clearThemeColors(): void {
    const root = document.documentElement;
    CSS_VARIABLES.forEach(variable => {
      root.style.removeProperty(variable);
    });
  }

  async function applyCustomTheme(themeName: string): Promise<void> {
    loading = true;
    try {
      const themeData = await invoke<CustomTheme>('load_custom_theme', { themeName });
      
      await invoke('update_settings', {
        updates: { theme: 'custom', custom_theme: themeName }
      });
      
      theme.set('custom');
      applyThemeColors(themeData.colors);
      selectedTheme = themeName;
      
      showStatus($_('themeManager.status.applied', { values: { name: themeData.name } }), 'success');
    } catch (err) {
      showStatus($_('themeManager.status.applyFailed', { values: { error: String(err) } }), 'error');
    } finally {
      loading = false;
    }
  }
  
  async function resetToDefault(): Promise<void> {
    try {
      await invoke('update_settings', {
        updates: { theme: 'dark', custom_theme: null }
      });
      
      theme.set('dark');
      clearThemeColors();
      selectedTheme = null;
      
      showStatus($_('themeManager.status.resetDone'), 'success');
    } catch (err) {
      showStatus($_('themeManager.status.resetFailed', { values: { error: String(err) } }), 'error');
    }
  }
  
  async function deleteTheme(themeName: string): Promise<void> {
    if (!confirm($_('themeManager.status.deleteConfirm', { values: { name: themeName } }))) {
      return;
    }
    
    try {
      await invoke('delete_custom_theme', { themeName });
      
      if (selectedTheme === themeName) {
        await resetToDefault();
      }
      
      await loadCustomThemes();
      showStatus($_('themeManager.status.deleted', { values: { name: themeName } }), 'success');
    } catch (err) {
      showStatus($_('themeManager.status.deleteFailed', { values: { error: String(err) } }), 'error');
    }
  }
  
  async function importTheme(): Promise<void> {
    loading = true;
    try {
      const themeName = await invoke<string>('import_theme_file');
      await loadCustomThemes();
      showStatus($_('themeManager.status.imported', { values: { name: themeName } }), 'success');
    } catch (err) {
      const errorMsg = String(err);
      if (!errorMsg.includes('cancelled')) {
        showStatus($_('themeManager.status.importFailed', { values: { error: errorMsg } }), 'error');
      }
    } finally {
      loading = false;
    }
  }
  
  async function exportTheme(): Promise<void> {
    if (!exportName.trim()) {
      showStatus($_('themeManager.status.nameRequired'), 'error');
      return;
    }
    
    loading = true;
    try {
      const themeData = await invoke<CustomTheme>('export_current_theme', {
        themeName: exportName,
        author: exportAuthor || null,
        description: exportDescription || null,
        isLight: exportAsLight
      });
      
      await invoke('save_custom_theme', { theme: themeData });
      await loadCustomThemes();
      
      showStatus($_('themeManager.status.exported', { values: { name: exportName } }), 'success');
      resetExportForm();
    } catch (err) {
      showStatus($_('themeManager.status.exportFailed', { values: { error: String(err) } }), 'error');
    } finally {
      loading = false;
    }
  }

  function resetExportForm(): void {
    showExportModal = false;
    exportName = '';
    exportAuthor = '';
    exportDescription = '';
    exportAsLight = false;
  }
  
  async function createExamples(): Promise<void> {
    loading = true;
    try {
      await invoke('create_example_themes');
      await loadCustomThemes();
      showStatus($_('themeManager.status.examplesAdded'), 'success');
    } catch (err) {
      showStatus($_('themeManager.status.examplesFailed', { values: { error: String(err) } }), 'error');
    } finally {
      loading = false;
    }
  }
  
  let statusTimer: ReturnType<typeof setTimeout> | undefined;

  function showStatus(msg: string, type: 'success' | 'error' | 'info'): void {
    // An older message's timer must not clear a newer message.
    clearTimeout(statusTimer);
    statusMsg = msg;
    statusType = type;
    statusTimer = setTimeout(() => statusMsg = '', 3000);
  }
  
  function getColorPreview(colors: ThemeColors): string[] {
    return [
      colors['bg-dark'],
      colors['bg-elevated'],
      colors.accent,
      colors['text-primary'],
      colors.success
    ];
  }

  function closeExportModal(): void {
    if (!loading) {
      showExportModal = false;
    }
  }

  function handleExportOverlayClick(event: MouseEvent): void {
    if (event.target === event.currentTarget) {
      closeExportModal();
    }
  }

  function handleExportOverlayKeydown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
      event.preventDefault();
      closeExportModal();
    }
  }

  function isThemeActive(themeName: string): boolean {
    return selectedTheme === themeName;
  }

  function normalizeThemeName(themeName: string): string {
    return themeName.replace(/_/g, ' ');
  }
</script>

<div class="theme-manager">
  <div class="manager-header">
    <h3>{$_('themeManager.title')}</h3>
    <div class="header-actions">
      <button class="btn-secondary" onclick={importTheme} disabled={loading}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>
          <polyline points="7 10 12 15 17 10"/>
          <line x1="12" y1="15" x2="12" y2="3"/>
        </svg>
        {$_('themeManager.import')}
      </button>
      <button class="btn-secondary" onclick={() => showExportModal = true}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>
          <polyline points="17 8 12 3 7 8"/>
          <line x1="12" y1="3" x2="12" y2="15"/>
        </svg>
        {$_('themeManager.exportCurrent')}
      </button>
      <button class="btn-secondary" onclick={createExamples} disabled={loading}>
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <circle cx="12" cy="12" r="10"/>
          <line x1="12" y1="8" x2="12" y2="16"/>
          <line x1="8" y1="12" x2="16" y2="12"/>
        </svg>
        {$_('themeManager.addExamples')}
      </button>
    </div>
  </div>
  
  {#if customThemes.length === 0}
    <div class="empty-state">
      <svg width="48" height="48" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/>
      </svg>
      <p>{$_('themeManager.empty')}</p>
      <p class="hint">{$_('themeManager.emptyHint')}</p>
    </div>
  {:else}
    <div class="themes-grid">
      {#each customThemes as themeName (themeName)}
        {@const isActive = isThemeActive(themeName)}
        {@const normalizedName = normalizeThemeName(themeName)}
        {@const themeData = themeDetails.get(themeName)}
        <div
          class="theme-card"
          class:active={isActive}
        >
          <div class="theme-info">
            <h4>{normalizedName}</h4>
            {#if themeData}
              <p class="theme-description">{themeData.description || $_('themeManager.customTheme')}</p>
              {#if themeData.author}
                <p class="theme-author">{$_('themeManager.by', { values: { author: themeData.author } })}</p>
              {/if}
              <div class="color-preview" role="img" aria-label={$_('themeManager.palette')}>
                {#each getColorPreview(themeData.colors) as color, index (color + index)}
                  <div class="color-swatch" style:background-color={isSafeThemeColor(color) ? color : null} title={color}></div>
                {/each}
              </div>
            {/if}
          </div>
          <div class="theme-actions">
            <button 
              class="btn-apply" 
              onclick={() => applyCustomTheme(themeName)}
              disabled={loading || isActive}
              type="button"
              aria-label={isActive ? $_('themeManager.activeAria') : $_('themeManager.applyAria', { values: { name: normalizedName } })}
            >
              {isActive ? $_('themeManager.active') : $_('themeManager.apply')}
            </button>
            <button 
              class="btn-delete" 
              onclick={() => deleteTheme(themeName)}
              disabled={loading}
              type="button"
              aria-label={$_('themeManager.deleteAria', { values: { name: normalizedName } })}
              title={$_('themeManager.deleteTitle')}
            >
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                <polyline points="3 6 5 6 21 6"/>
                <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>
              </svg>
            </button>
          </div>
        </div>
      {/each}
    </div>
  {/if}
  
  <div class="manager-footer">
    <button class="btn-reset" onclick={resetToDefault}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <polyline points="1 4 1 10 7 10"/>
        <path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10"/>
      </svg>
      {$_('themeManager.reset')}
    </button>
  </div>
  
  {#if statusMsg}
    <div class="status-message {statusType}">
      {statusMsg}
    </div>
  {/if}
</div>

{#if showExportModal}
  <div
    class="modal-overlay"
    onclick={handleExportOverlayClick}
    onkeydown={handleExportOverlayKeydown}
    role="button"
    tabindex="0"
    aria-label={$_('themeManager.closeExport')}
  >
    <div class="modal-content">
      <div class="modal-header">
        <h3>{$_('themeManager.exportTitle')}</h3>
        <button class="btn-close" onclick={closeExportModal} aria-label={$_('themeManager.closeExport')}>
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <line x1="18" y1="6" x2="6" y2="18"/>
            <line x1="6" y1="6" x2="18" y2="18"/>
          </svg>
        </button>
      </div>
      
      <div class="modal-body">
        <div class="form-group">
          <label for="theme-name">{$_('themeManager.nameLabel')}</label>
          <input 
            type="text" 
            id="theme-name" 
            bind:value={exportName}
            placeholder={$_('themeManager.namePlaceholder')}
          />
        </div>
        
        <div class="form-group">
          <label for="theme-author">{$_('themeManager.author')}</label>
          <input 
            type="text" 
            id="theme-author" 
            bind:value={exportAuthor}
            placeholder={$_('themeManager.authorPlaceholder')}
          />
        </div>
        
        <div class="form-group">
          <label for="theme-description">{$_('themeManager.description')}</label>
          <textarea 
            id="theme-description" 
            bind:value={exportDescription}
            placeholder={$_('themeManager.descriptionPlaceholder')}
            rows="3"
          ></textarea>
        </div>
        
        <div class="form-group">
          <label class="checkbox-label">
            <input type="checkbox" bind:checked={exportAsLight} />
            <span>{$_('themeManager.asLight')}</span>
          </label>
          <p class="form-hint">
            {$_('themeManager.asLightHint')}
          </p>
        </div>
      </div>
      
      <div class="modal-footer">
        <button class="btn-secondary" onclick={closeExportModal}>
          {$_('themeManager.cancel')}
        </button>
        <button class="btn-primary" onclick={exportTheme} disabled={loading}>
          {loading ? $_('themeManager.exporting') : $_('themeManager.export')}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .theme-manager {
    margin-top: 32px;
    padding: 24px;
    background: var(--bg-surface);
    border-radius: var(--radius);
    border: 1px solid var(--border);
  }
  
  .manager-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 24px;
  }
  
  .manager-header h3 {
    font-size: 18px;
    font-weight: 600;
    margin: 0;
  }
  
  .header-actions {
    display: flex;
    gap: 8px;
  }
  
  .btn-secondary {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 13px;
    font-weight: 500;
    cursor: pointer;
    transition: all 0.15s;
    font-family: inherit;
  }
  
  .btn-secondary:hover:not(:disabled) {
    background: var(--bg-hover);
    border-color: var(--accent);
    color: var(--accent);
  }
  
  .btn-secondary:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  
  .btn-secondary svg {
    flex-shrink: 0;
  }
  
  .empty-state {
    text-align: center;
    padding: 48px 24px;
    color: var(--text-secondary);
  }
  
  .empty-state svg {
    margin-bottom: 16px;
    opacity: 0.5;
  }
  
  .empty-state p {
    margin: 8px 0;
  }
  
  .empty-state .hint {
    font-size: 13px;
    color: var(--text-tertiary);
  }
  
  .themes-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(280px, 1fr));
    gap: 16px;
    margin-bottom: 24px;
  }
  
  .theme-card {
    padding: 16px;
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    transition: all 0.2s;
  }
  
  .theme-card:hover {
    border-color: var(--accent);
    transform: translateY(-2px);
  }
  
  .theme-card.active {
    border-color: var(--accent);
    background: var(--accent-dim);
  }
  
  .theme-info h4 {
    font-size: 15px;
    font-weight: 600;
    margin: 0 0 8px 0;
    text-transform: capitalize;
  }
  
  .theme-description {
    font-size: 13px;
    color: var(--text-secondary);
    margin: 4px 0;
  }
  
  .theme-author {
    font-size: 12px;
    color: var(--text-tertiary);
    margin: 4px 0 12px 0;
  }
  
  .color-preview {
    display: flex;
    gap: 6px;
    margin: 12px 0;
  }
  
  .color-swatch {
    width: 32px;
    height: 32px;
    border-radius: 6px;
    border: 1px solid var(--border);
  }
  
  .theme-actions {
    display: flex;
    gap: 8px;
    margin-top: 12px;
  }
  
  .btn-apply {
    flex: 1;
    padding: 8px 16px;
    border: none;
    border-radius: var(--radius);
    background: var(--accent);
    color: white;
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
    transition: all 0.15s;
    font-family: inherit;
  }
  
  .btn-apply:hover:not(:disabled) {
    background: var(--accent-hover);
  }
  
  .btn-apply:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  
  .btn-delete {
    width: 36px;
    height: 36px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-secondary);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: all 0.15s;
  }
  
  .btn-delete:hover:not(:disabled) {
    background: var(--bg-hover);
    border-color: var(--error);
    color: var(--error);
  }
  
  .btn-delete:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
  
  .manager-footer {
    padding-top: 16px;
    border-top: 1px solid var(--border);
  }
  
  .btn-reset {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 18px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 14px;
    font-weight: 500;
    cursor: pointer;
    transition: all 0.15s;
    font-family: inherit;
  }
  
  .btn-reset:hover {
    background: var(--bg-hover);
    border-color: var(--warning);
    color: var(--warning);
  }
  
  .btn-reset svg {
    flex-shrink: 0;
  }
  
  .status-message {
    margin-top: 16px;
    padding: 10px 14px;
    border-radius: var(--radius);
    font-size: 13px;
  }
  
  .status-message.success {
    background: rgba(29, 185, 84, 0.1);
    color: var(--success);
    border: 1px solid rgba(29, 185, 84, 0.2);
  }
  
  .status-message.error {
    background: rgba(231, 76, 60, 0.1);
    color: var(--error);
    border: 1px solid rgba(231, 76, 60, 0.2);
  }
  
  .status-message.info {
    background: var(--accent-dim);
    color: var(--accent);
    border: 1px solid rgba(162, 56, 255, 0.2);
  }
  
  .modal-overlay {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    background: rgba(0, 0, 0, 0.6);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 1000;
    backdrop-filter: blur(4px);
  }
  
  .modal-content {
    background: var(--bg-dark);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    width: 90%;
    max-width: 480px;
    max-height: 90vh;
    overflow-y: auto;
  }
  
  .modal-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 20px 24px;
    border-bottom: 1px solid var(--border);
  }
  
  .modal-header h3 {
    font-size: 18px;
    font-weight: 600;
    margin: 0;
  }
  
  .btn-close {
    width: 32px;
    height: 32px;
    padding: 0;
    border: none;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-sm);
    transition: all 0.15s;
  }
  
  .btn-close:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }
  
  .modal-body {
    padding: 24px;
  }
  
  .form-group {
    margin-bottom: 20px;
  }
  
  .form-group label {
    display: block;
    font-size: 14px;
    font-weight: 600;
    margin-bottom: 8px;
  }
  
  .form-group input[type="text"],
  .form-group textarea {
    width: 100%;
    padding: 10px 14px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-elevated);
    color: var(--text-primary);
    font-size: 14px;
    outline: none;
    transition: border-color 0.2s;
    font-family: inherit;
    resize: vertical;
  }
  
  .form-group input:focus,
  .form-group textarea:focus {
    border-color: var(--accent);
  }
  
  .checkbox-label {
    display: flex;
    align-items: center;
    gap: 10px;
    cursor: pointer;
    font-weight: 500;
  }
  
  .checkbox-label input[type="checkbox"] {
    width: 18px;
    height: 18px;
    cursor: pointer;
  }
  
  .form-hint {
    font-size: 12px;
    color: var(--text-tertiary);
    margin-top: 6px;
    line-height: 1.5;
  }
  
  .modal-footer {
    display: flex;
    justify-content: flex-end;
    gap: 12px;
    padding: 16px 24px;
    border-top: 1px solid var(--border);
  }
  
  .btn-primary {
    padding: 10px 24px;
    border: none;
    border-radius: var(--radius);
    background: var(--accent);
    color: white;
    font-size: 14px;
    font-weight: 600;
    cursor: pointer;
    transition: all 0.15s;
    font-family: inherit;
  }
  
  .btn-primary:hover:not(:disabled) {
    background: var(--accent-hover);
  }
  
  .btn-primary:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>
