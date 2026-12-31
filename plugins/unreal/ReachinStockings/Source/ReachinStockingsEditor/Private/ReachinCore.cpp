#include "ReachinCore.h"

#include "Containers/StringConv.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformProcess.h"
#include "Interfaces/IPluginManager.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"

namespace Reachin
{
namespace
{
constexpr int64 MaxRecipeBytes = 1024 * 1024;
constexpr size_t MaxVertices = 4 * 1024 * 1024;
constexpr size_t MaxIndices = 12 * 1024 * 1024;

template <typename T>
T LoadSymbol(void* Handle, const TCHAR* Name)
{
    return reinterpret_cast<T>(FPlatformProcess::GetDllExport(Handle, Name));
}

class FCoreLibrary
{
public:
    FCoreLibrary() = default;
    FCoreLibrary(const FCoreLibrary&) = delete;
    FCoreLibrary& operator=(const FCoreLibrary&) = delete;

    ~FCoreLibrary()
    {
        if (Handle)
        {
            FPlatformProcess::FreeDllHandle(Handle);
        }
    }

    bool Open(FString& Error)
    {
        const FString Path = PluginRelativePath(TEXT("Binaries/ThirdParty/Reachin/Win64/reachin_ffi.dll"));
        if (Path.IsEmpty() || !IFileManager::Get().FileExists(*Path))
        {
            Error = TEXT("ReachinStockings core DLL is missing. Restage the Win64 plugin with its ABI 1.0 core.");
            return false;
        }
        Handle = FPlatformProcess::GetDllHandle(*Path);
        if (!Handle)
        {
            Error = TEXT("ReachinStockings core DLL could not load. Check the Win64 build and its runtime dependencies.");
            return false;
        }
        const auto Version = LoadSymbol<decltype(&reachin_abi_version)>(Handle, TEXT("reachin_abi_version"));
        if (!Version)
        {
            Error = TEXT("The bundled DLL does not provide the ReachinStockings versioned ABI.");
            return false;
        }
        const ReachinAbiVersion AbiVersion = Version();
        Capabilities = AbiVersion.capabilities;
        if (!ValidateAbi(AbiVersion, Error))
        {
            return false;
        }
        const auto Compatible = LoadSymbol<decltype(&reachin_abi_is_compatible)>(Handle, TEXT("reachin_abi_is_compatible"));
        if (!Compatible || !Compatible(REACHIN_ABI_MAJOR, REACHIN_ABI_MINOR))
        {
            Error = TEXT("The core DLL rejected the plugin's ReachinStockings ABI version.");
            return false;
        }
        Generate = LoadSymbol<decltype(Generate)>(Handle, TEXT("reachin_generate_static_assets"));
        Release = LoadSymbol<decltype(Release)>(Handle, TEXT("reachin_static_assets_free"));
        GetLod = LoadSymbol<decltype(GetLod)>(Handle, TEXT("reachin_assets_get_lod_mesh"));
        GetAlignment = LoadSymbol<decltype(GetAlignment)>(Handle, TEXT("reachin_assets_get_alignment"));
        LastError = LoadSymbol<decltype(LastError)>(Handle, TEXT("reachin_last_error_message"));
        LastErrorLength = LoadSymbol<decltype(LastErrorLength)>(Handle, TEXT("reachin_last_error_len"));
        GetRenderBudgetJson = LoadSymbol<decltype(GetRenderBudgetJson)>(Handle, TEXT("reachin_assets_get_render_budget_json_v1"));
        if (!Generate || !Release || !GetLod || !GetAlignment || !LastError || !LastErrorLength)
        {
            Error = TEXT("The ReachinStockings DLL is missing one or more required ABI functions.");
            return false;
        }
        return true;
    }

    bool EnableMaterialRead(FString& Error)
    {
        constexpr uint32 Required = REACHIN_CAP_OPENPBR_SURFACE | REACHIN_CAP_TEXTURES_RAW;
        if ((Capabilities & Required) != Required)
        {
            Error = TEXT("The core lacks native material/texture capabilities.");
            return false;
        }
        GetInfo = LoadSymbol<decltype(GetInfo)>(Handle, TEXT("reachin_assets_get_info"));
        GetMaterial = LoadSymbol<decltype(GetMaterial)>(Handle, TEXT("reachin_assets_get_material"));
        GetTexture = LoadSymbol<decltype(GetTexture)>(Handle, TEXT("reachin_assets_get_texture_u8"));
        if (!GetInfo || !GetMaterial || !GetTexture)
        {
            Error = TEXT("The core DLL lacks one or more native material getters.");
            return false;
        }
        return true;
    }

    FString Failure(const TCHAR* Operation, int32 Status) const
    {
        // The pointer is borrowed thread-local state. Copy it before any further fallible ABI call.
        const char* Bytes = LastError();
        const size_t Count = LastErrorLength();
        if (Bytes && Count > 0 && Count <= static_cast<size_t>(MAX_int32))
        {
            const FUTF8ToTCHAR Message(Bytes, static_cast<int32>(Count));
            return FString::Printf(TEXT("%s (ABI status %d): %s"), Operation, Status,
                *FString(Message.Length(), Message.Get()));
        }
        return FString::Printf(TEXT("%s (ABI status %d)."), Operation, Status);
    }

    decltype(&reachin_generate_static_assets) Generate = nullptr;
    decltype(&reachin_static_assets_free) Release = nullptr;
    decltype(&reachin_assets_get_lod_mesh) GetLod = nullptr;
    decltype(&reachin_assets_get_alignment) GetAlignment = nullptr;
    decltype(&reachin_assets_get_info) GetInfo = nullptr;
    decltype(&reachin_assets_get_material) GetMaterial = nullptr;
    decltype(&reachin_assets_get_texture_u8) GetTexture = nullptr;
    decltype(&reachin_assets_get_render_budget_json_v1) GetRenderBudgetJson = nullptr;
    uint32 Capabilities = 0;
    decltype(&reachin_last_error_message) LastError = nullptr;
    decltype(&reachin_last_error_len) LastErrorLength = nullptr;

private:
    void* Handle = nullptr;
};

struct FOwnedAssets
{
    explicit FOwnedAssets(decltype(&reachin_static_assets_free) InRelease) : Release(InRelease) {}
    FOwnedAssets(const FOwnedAssets&) = delete;
    FOwnedAssets& operator=(const FOwnedAssets&) = delete;
    ~FOwnedAssets()
    {
        if (Value)
        {
            Release(Value);
        }
    }

    ReachinStaticAssets* Value = nullptr;
    decltype(&reachin_static_assets_free) Release;
};
}

FString PluginRelativePath(const TCHAR* Relative)
{
    const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("ReachinStockings"));
    return Plugin ? FPaths::ConvertRelativePathToFull(Plugin->GetBaseDir() / Relative) : FString();
}

bool ReadRecipe(const FString& Path, FString& Json, FString& Error)
{
    const int64 Size = IFileManager::Get().FileSize(*Path);
    if (Size <= 0 || Size > MaxRecipeBytes || !FFileHelper::LoadFileToString(Json, *Path))
    {
        Error = TEXT("Could not read the recipe. Select a nonempty .rsk.json file of at most 1 MiB.");
        return false;
    }
    return true;
}

bool ValidateAbi(const ReachinAbiVersion& Version, FString& Error)
{
    constexpr uint32 Required = REACHIN_CAP_EXPLICIT_BODY | REACHIN_CAP_BUNDLED_BODY;
    if (Version.abi_major != REACHIN_ABI_MAJOR
        || (Version.capabilities & Required) != Required)
    {
        Error = FString::Printf(TEXT("Incompatible ReachinStockings core ABI %u.%u.%u; need ABI %u.%u with static body capabilities."),
            Version.abi_major, Version.abi_minor, Version.abi_patch, REACHIN_ABI_MAJOR, REACHIN_ABI_MINOR);
        return false;
    }
    return true;
}

bool GenerateCoreMesh(const FString& Recipe, const TArray<float>& Positions,
    const TArray<uint32>& Indices, bool bExplicitBody, FCoreMesh& Output, FString& Error, bool bCaptureMaterial, bool bEnableMicroNormal, bool bEnableKnitDirection)
{
    const FTCHARToUTF8 Bytes(*Recipe);
    if (Bytes.Length() <= 0 || Bytes.Length() > MaxRecipeBytes)
    {
        Error = TEXT("The UTF-8 recipe must be nonempty and at most 1 MiB.");
        return false;
    }
    FCoreLibrary Library;
    if (!Library.Open(Error) || (bCaptureMaterial && !Library.EnableMaterialRead(Error)))
    {
        return false;
    }
    FOwnedAssets Assets(Library.Release);
    ReachinGenerateRequest Request{};
    Request.abi_major = REACHIN_ABI_MAJOR;
    Request.abi_minor = REACHIN_ABI_MINOR;
    Request.struct_size = static_cast<uint32>(sizeof(Request));
    Request.body_kind = bExplicitBody ? REACHIN_BODY_MESH : REACHIN_BODY_BUNDLED;
    Request.recipe_json = reinterpret_cast<const uint8_t*>(Bytes.Get());
    Request.recipe_json_len = static_cast<size_t>(Bytes.Length());
    if (bExplicitBody)
    {
        Request.body_positions = Positions.GetData();
        Request.body_position_floats = static_cast<size_t>(Positions.Num());
        Request.body_indices = Indices.GetData();
        Request.body_index_count = static_cast<size_t>(Indices.Num());
    }

    int32 Status = Library.Generate(&Request, &Assets.Value);
    if (Status != REACHIN_STATUS_OK)
    {
        Error = Library.Failure(TEXT("Static stocking generation failed"), Status);
        return false;
    }
    if (!Assets.Value)
    {
        Error = TEXT("The core returned success without an asset handle.");
        return false;
    }

    ReachinLodMeshView View{};
    Status = Library.GetLod(Assets.Value, 0, &View);
    if (Status != REACHIN_STATUS_OK)
    {
        Error = Library.Failure(TEXT("Could not read core LOD0"), Status);
        return false;
    }
    if (View.lod_index != 0 || !View.vertices || !View.indices || View.vertex_count < 3
        || View.vertex_count > MaxVertices || View.index_count < 3 || View.index_count > MaxIndices
        || View.index_count % 3 != 0 || View.triangle_count != View.index_count / 3
        || (View.flags & REACHIN_LOD_TOPOLOGY_MATCHES) == 0)
    {
        Error = TEXT("The core did not return a valid, topology-matched LOD0 triangle mesh.");
        return false;
    }

    FCoreMesh Candidate;
    if (bExplicitBody)
    {
        ReachinBodyAlignment Alignment{};
        Status = Library.GetAlignment(Assets.Value, &Alignment);
        if (Status != REACHIN_STATUS_OK)
        {
            Error = Library.Failure(TEXT("Could not read selected-body alignment"), Status);
            return false;
        }
        Candidate.Alignment = Alignment;
    }
    Candidate.bHasTangents = (View.flags & REACHIN_LOD_HAS_TANGENTS) != 0;
    Candidate.Vertices.Append(View.vertices, static_cast<int32>(View.vertex_count));
    Candidate.Indices.Append(View.indices, static_cast<int32>(View.index_count));
    if (Library.GetRenderBudgetJson)
    {
        const char* JsonPtr = nullptr;
        size_t JsonLen = 0;
        Status = Library.GetRenderBudgetJson(Assets.Value, &JsonPtr, &JsonLen);
        if (Status == REACHIN_STATUS_OK)
        {
            if (JsonPtr && JsonLen > 0 && JsonLen <= static_cast<size_t>(MAX_int32))
            {
                const FUTF8ToTCHAR BudgetJson(JsonPtr, static_cast<int32>(JsonLen));
                Candidate.RenderBudgetJson = FString(BudgetJson.Length(), BudgetJson.Get());
            }
        }
        else if (Status != REACHIN_STATUS_NOT_AVAILABLE)
        {
            Error = Library.Failure(TEXT("Could not read render budget receipt"), Status);
            return false;
        }
    }
    if (bCaptureMaterial)
    {
        ReachinAssetsInfo Info{};
        ReachinOpenPbrSurface Surface{};
        Status = Library.GetInfo(Assets.Value, &Info);
        if (Status != REACHIN_STATUS_OK)
        {
            Error = Library.Failure(TEXT("Could not read material metadata"), Status);
            return false;
        }
        Status = Library.GetMaterial(Assets.Value, &Surface);
        if (Status != REACHIN_STATUS_OK)
        {
            Error = Library.Failure(TEXT("Could not read material surface"), Status);
            return false;
        }
        FNativeMaterialPayload Material;
        auto Read = [&](uint32 Kind, ReachinImageView& Image, FString& Why) -> int32
        {
            const int32 Result = Library.GetTexture(Assets.Value, Kind, &Image);
            if (Result != REACHIN_STATUS_OK)
                Why = Library.Failure(TEXT("Could not read core texture"), Result);
            return Result;
        };
        if (!CaptureNativeMaterial(Info, Surface, Candidate.bHasTangents, Read, Material, Error, Recipe, bEnableMicroNormal, bEnableKnitDirection))
            return false;
        Candidate.Material = MoveTemp(Material);
    }
    Output = MoveTemp(Candidate);
    return true;
}
}
