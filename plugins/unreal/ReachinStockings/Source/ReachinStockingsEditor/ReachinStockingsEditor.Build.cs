using System.IO;
using UnrealBuildTool;

public class ReachinStockingsEditor : ModuleRules
{
    public ReachinStockingsEditor(ReadOnlyTargetRules Target) : base(Target)
    {
        PCHUsage = PCHUsageMode.UseExplicitOrSharedPCHs;
        PrivateDependencyModuleNames.AddRange(new[] {
            "Core", "CoreUObject", "Engine", "UnrealEd", "Projects", "MeshDescription",
            "StaticMeshDescription", "AssetRegistry", "ContentBrowser", "DesktopPlatform",
            "ToolMenus", "Slate", "SlateCore", "Json", "MaterialEditor", "RenderCore", "RHI"
        });

        string include = Path.Combine(PluginDirectory, "ThirdParty", "Reachin", "include");
        if (!File.Exists(Path.Combine(include, "reachin_ffi.h")))
        {
            throw new BuildException("Stage ReachinStockings with plugins/unreal/stage_plugin.py before building.");
        }
        PrivateIncludePaths.Add(include);

        string dll = Path.Combine(PluginDirectory, "Binaries", "ThirdParty", "Reachin", "Win64", "reachin_ffi.dll");
        // Do not link the library: the editor must start even if this optional runtime is absent.
        if (File.Exists(dll))
        {
            RuntimeDependencies.Add(dll, StagedFileType.NonUFS);
        }
    }
}
