import { getOsName } from '../utils/paths';
import './SaveLocations.css';

export function SaveLocations() {
  const os = getOsName();

  return (
    <div className="setup-saves-table">
      {os === 'macOS' && (
        <>
          <h4>Sandbox on (default)</h4>
          <div className="setup-save-row">
            <span className="setup-save-engine">Every game</span>
            <span className="setup-save-loc">~/Library/Application Support/com.vncove.desktop/sandboxes/</span>
          </div>
          <h4>Sandbox off</h4>
          <div className="setup-save-row">
            <span className="setup-save-engine">Ren’Py</span>
            <span className="setup-save-loc">~/Library/RenPy/&lt;Game&gt;/</span>
          </div>
          <div className="setup-save-row">
            <span className="setup-save-engine">Godot</span>
            <span className="setup-save-loc">~/Library/Application Support/Godot/app_userdata/</span>
          </div>
          <div className="setup-save-row">
            <span className="setup-save-engine">Unity</span>
            <span className="setup-save-loc">~/Library/Application Support/&lt;Company&gt;/&lt;Game&gt;/</span>
          </div>
        </>
      )}

      {os === 'Windows' && (
        <>
          <h4>Sandbox on (default)</h4>
          <div className="setup-save-row">
            <span className="setup-save-engine">Every game</span>
            <span className="setup-save-loc">%APPDATA%\com.vncove.desktop\sandboxes\</span>
          </div>
          <h4>Sandbox off</h4>
          <div className="setup-save-row">
            <span className="setup-save-engine">Ren’Py</span>
            <span className="setup-save-loc">%APPDATA%\RenPy\&lt;Game&gt;\</span>
          </div>
          <div className="setup-save-row">
            <span className="setup-save-engine">Godot</span>
            <span className="setup-save-loc">%APPDATA%\Godot\app_userdata\&lt;Game&gt;\</span>
          </div>
          <div className="setup-save-row">
            <span className="setup-save-engine">Unity</span>
            <span className="setup-save-loc">%USERPROFILE%\AppData\LocalLow\&lt;Company&gt;\&lt;Game&gt;\</span>
          </div>
        </>
      )}

      {os === 'Linux' && (
        <>
          <h4>Sandbox on (default)</h4>
          <div className="setup-save-row">
            <span className="setup-save-engine">Every game</span>
            <span className="setup-save-loc">~/.local/share/com.vncove.desktop/sandboxes/</span>
          </div>
          <h4>Sandbox off</h4>
          <div className="setup-save-row">
            <span className="setup-save-engine">Ren’Py</span>
            <span className="setup-save-loc">~/.renpy/&lt;Game&gt;/</span>
          </div>
          <div className="setup-save-row">
            <span className="setup-save-engine">Godot</span>
            <span className="setup-save-loc">~/.local/share/godot/app_userdata/</span>
          </div>
          <div className="setup-save-row">
            <span className="setup-save-engine">Unity</span>
            <span className="setup-save-loc">~/.config/unity3d/&lt;Company&gt;/&lt;Game&gt;/</span>
          </div>
        </>
      )}
    </div>
  );
}
