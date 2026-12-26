#include "ReachinNativeMaterial.h"

#include "Engine/Texture2D.h"
#include "Dom/JsonObject.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "MaterialEditingLibrary.h"
#include "Materials/Material.h"
#include "Materials/MaterialFunction.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Materials/MaterialExpressionAbs.h"
#include "Materials/MaterialExpressionAdd.h"
#include "Materials/MaterialExpressionCameraVectorWS.h"
#include "Materials/MaterialExpressionClamp.h"
#include "Materials/MaterialExpressionComponentMask.h"
#include "Materials/MaterialExpressionConstant.h"
#include "Materials/MaterialExpressionConstant2Vector.h"
#include "Materials/MaterialExpressionConstant3Vector.h"
#include "Materials/MaterialExpressionCrossProduct.h"
#include "Materials/MaterialExpressionTextureCoordinate.h"
#include "Materials/MaterialExpressionDivide.h"
#include "Materials/MaterialExpressionDotProduct.h"
#include "Materials/MaterialExpressionFunctionInput.h"
#include "Materials/MaterialExpressionFunctionOutput.h"
#include "Materials/MaterialExpressionIf.h"
#include "Materials/MaterialExpressionLinearInterpolate.h"
#include "Materials/MaterialExpressionMaterialFunctionCall.h"
#include "Materials/MaterialExpressionMax.h"
#include "Materials/MaterialExpressionMultiply.h"
#include "Materials/MaterialExpressionNormalize.h"
#include "Materials/MaterialExpressionPower.h"
#include "Materials/MaterialExpressionScalarParameter.h"
#include "Materials/MaterialExpressionSubstrate.h"
#include "Materials/MaterialExpressionSquareRoot.h"
#include "Materials/MaterialExpressionTransform.h"
#include "Materials/MaterialExpressionTwoSidedSign.h"
#include "Materials/MaterialExpressionSubtract.h"
#include "Materials/MaterialExpressionTextureSampleParameter2D.h"
#include "Materials/MaterialExpressionVectorParameter.h"
#include "Materials/MaterialExpressionVertexNormalWS.h"
#include "Materials/MaterialExpressionVertexTangentWS.h"
#include "RenderUtils.h"
#include "RenderingThread.h"
#include "TextureCompiler.h"
#include "TextureResource.h"
#include "MaterialShared.h"
#include "RHI.h"
#include "Misc/App.h"
#include "Misc/PackageName.h"

#include <limits>

namespace Reachin
{
namespace
{
    constexpr float OpticalMinCosine = 0.09f;
    constexpr float OpticalMinCoverage = 1.0e-6f;
    constexpr float OpticalPartitionLimit =
        1.0f + 4.0f * std::numeric_limits<float>::epsilon();

    bool Unit(float V) { return FMath::IsFinite(V) && V >= 0 && V <= 1; }
    bool UnitRGB(const float (&RGB)[3]) { return Unit(RGB[0]) && Unit(RGB[1]) && Unit(RGB[2]); }
    bool ValidSurface(const ReachinOpenPbrSurface& M)
    {
        // Beta is validated individually so broken Optics metadata can still
        // fall back to baked alpha. Unused fields remain in Surface.
        return Unit(M.base_weight) && UnitRGB(M.base_color) &&
            Unit(M.base_diffuse_roughness) && Unit(M.base_metalness) &&
            Unit(M.specular_weight) && UnitRGB(M.specular_color) &&
            Unit(M.specular_roughness) && Unit(M.specular_roughness_anisotropy) &&
            FMath::IsFinite(M.specular_ior) && M.specular_ior >= 1.0f && M.specular_ior <= 3.0f &&
            Unit(M.coat_weight) && UnitRGB(M.coat_color) && Unit(M.coat_roughness) &&
            Unit(M.coat_roughness_anisotropy) && FMath::IsFinite(M.coat_ior) &&
            M.coat_ior >= 1.0f && M.coat_ior <= 3.0f && Unit(M.coat_darkening) &&
            Unit(M.fuzz_weight) && UnitRGB(M.fuzz_color) && Unit(M.fuzz_roughness) &&
            Unit(M.geometry_opacity) && M.geometry_thin_walled <= 1;
    }

    bool IsPeriodicMicroMap(ENativeMap Kind)
    {
        return Kind==ENativeMap::MicroNormal || Kind==ENativeMap::KnitAxis;
    }

    bool ValidImage(const ReachinImageView& V, const ReachinAssetsInfo& Info,
                   ENativeMap Kind, const ReachinOpenPbrSurface& Surface)
    {
        const bool bOptics = Kind == ENativeMap::Optics;
        const uint32 ExpectedChannels = bOptics ? 3u : 4u;
        const uint32 ExpectedSpace = Kind == ENativeMap::BaseColor ?
            REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A : REACHIN_COLORSPACE_LINEAR;
        if (!V.data || V.width == 0 || V.width > 4096 || V.height != V.width ||
            V.width != (IsPeriodicMicroMap(Kind) ? Info.micro_detail_resolution : Info.texture_resolution) ||
            V.channels != ExpectedChannels ||
            V.color_space != ExpectedSpace ||
            V.byte_len != size_t(V.width) * V.height * ExpectedChannels)
        {
            return false;
        }
        if (IsPeriodicMicroMap(Kind))
            return V.width >= 64 && V.width <= 1024 && (V.width & (V.width-1)) == 0;
        return !bOptics || ((Info.result_flags & REACHIN_RESULT_HAS_OPTICS_V1) != 0 &&
            V.width >= 256 && V.width <= 1024 &&
            Info.optics_v1_width == V.width && Info.optics_v1_height == V.height &&
            FMath::IsFinite(Surface.stocking_ext.fresnel_beta) &&
            Surface.stocking_ext.fresnel_beta >= 0.0f);
    }

    FNativeImage CopyImage(const ReachinImageView& V, ENativeMap Kind, uint32 Flags)
    {
        FNativeImage Image;
        Image.Width = int32(V.width);
        Image.Height = int32(V.height);
        Image.bSRGB = Kind == ENativeMap::BaseColor;
        const int32 Count = Image.Width * Image.Height;
        Image.BGRA.SetNumUninitialized(Count * 4);
        const bool bFlipGreen = (Kind == ENativeMap::Normal || Kind == ENativeMap::MicroNormal) &&
            (Flags & REACHIN_RESULT_NORMAL_DX) == 0;
        for (int32 I = 0; I < Count; ++I)
        {
            const uint8* Src = V.data + size_t(I) * V.channels;
            uint8* Dst = Image.BGRA.GetData() + 4 * I;
            Dst[0] = Src[2];
            Dst[1] = bFlipGreen ? uint8(255 - Src[1]) : Src[1];
            Dst[2] = Src[0];
            Dst[3] = V.channels == 4 ? Src[3] : 255;
        }
        return Image;
    }

    bool ReadMap(const ReachinAssetsInfo& Info, const ReachinOpenPbrSurface& Surface,
        FReadTexture Read, uint32 AbiKind, ENativeMap Kind, const TCHAR* Name,
        TOptional<FNativeImage>& Out, TArray<FString>& Warnings, FString& Error)
    {
        ReachinImageView View{};
        FString LastError;
        const int32 Status = Read(AbiKind, View, LastError);
        if (Status == REACHIN_STATUS_NOT_AVAILABLE ||
            (IsPeriodicMicroMap(Kind) && Status == REACHIN_STATUS_OUT_OF_RANGE))
        {
            Warnings.Add(FString::Printf(TEXT("%s unavailable; use documented fallback."), Name));
            return true;
        }
        if (Status != REACHIN_STATUS_OK)
        {
            Error = FString::Printf(TEXT("Could not read %s (ABI %d): %s"), Name, Status, *LastError);
            return false;
        }
        if (!ValidImage(View, Info, Kind, Surface))
        {
            Warnings.Add(FString::Printf(TEXT("Invalid %s descriptor; use documented fallback."), Name));
            return true;
        }
        Out = CopyImage(View, Kind, Info.result_flags);
        return true;
    }

    // Validate stage images anew because callers can hold/edit their copy;
    // never publish a malformed texture or reuse an existing object.
    bool PreparedImageValid(const FNativeImage& I)
    {
        return I.Width > 0 && I.Width <= 4096 && I.Height == I.Width &&
            I.BGRA.Num() == int64(I.Width) * I.Height * 4;
    }
    bool NewBuildTarget(const UObject* O, bool bUnregistered)
    {
        if (!O || O->HasAnyFlags(RF_Public | RF_Standalone) || O->IsAsset()) return false;
        if (O->HasAnyFlags(RF_Transient) && O->GetOutermost() == GetTransientPackage()) return true;
        return bUnregistered && !O->HasAnyFlags(RF_Transient)
            && O->GetOuter() == O->GetOutermost()
            && O->GetOutermost()->GetName().StartsWith(TEXT("/Game/"))
            && !FPackageName::DoesPackageExist(O->GetOutermost()->GetName());
    }
    bool InitTexture(const TOptional<FNativeImage>& Data, UTexture2D* Texture, bool bUnregistered, bool bMicro = false)
    {
        if (!Data.IsSet())
        {
            return Texture == nullptr;
        }
        if (!NewBuildTarget(Texture, bUnregistered) || !PreparedImageValid(Data.GetValue()) ||
            Texture->Source.IsValid())
        {
            return false;
        }
        const FNativeImage& I = Data.GetValue();
        Texture->Source.Init(I.Width, I.Height, 1, 1, TSF_BGRA8, I.BGRA.GetData());
        // Uncompressed linear channels for data textures; no alpha discard or
        // mip/compression cross-channel perturbations in this baseline.
        Texture->SRGB = I.bSRGB;
        Texture->CompressionSettings = TC_Default;
        Texture->CompressionNone = true;
        Texture->CompressionNoAlpha = false;
        Texture->bFlipGreenChannel = false;
        Texture->MipGenSettings = bMicro ? TMGS_SimpleAverage : TMGS_NoMipmaps;
        Texture->AddressX = TA_Wrap;
        Texture->AddressY = bMicro ? TA_Wrap : TA_Clamp;
        Texture->Filter = bMicro ? TF_Trilinear : TF_Bilinear;
        Texture->NeverStream = true;
        Texture->VirtualTextureStreaming = false;
        Texture->PostEditChange();
        return true;
    }
}

bool FinishNativeTextures(TArrayView<UTexture2D* const> Textures, FString& Error, bool bUnregistered)
{
    TArray<UTexture*> Pending;
    for (UTexture2D* Texture : Textures)
    {
        if (!Texture) continue;
        if (!NewBuildTarget(Texture, bUnregistered) || !Texture->Source.IsValid())
        {
            Error = TEXT("Expected a valid unregistered staging texture");
            return false;
        }
        Pending.Add(Texture);
    }
    FTextureCompilingManager::Get().FinishCompilation(Pending);
    FlushRenderingCommands();
    for (UTexture2D* Texture : Textures)
    {
        if (!Texture) continue;
        const FTextureResource* Resource = Texture->GetResource();
        if (Texture->IsCompiling() || !Resource || !Resource->IsInitialized() ||
            !Resource->TextureRHI.IsValid() || Resource->GetSizeX() != uint32(Texture->Source.GetSizeX()) ||
            Resource->GetSizeY() != uint32(Texture->Source.GetSizeY()))
        {
            Error = TEXT("Native staging texture resource is unavailable: ") + Texture->GetName();
            return false;
        }
    }
    return true;
}

bool ResolveMicroTileScale(const FString& Recipe, const ReachinAssetsInfo& Info, FVector2f& Scale)
{
    Scale = FVector2f(6,6);
    if ((Info.result_flags & REACHIN_RESULT_HAS_REFERENCE) == 0) return false;
    TSharedPtr<FJsonObject> Root;
    if (!FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(Recipe), Root) || !Root) return false;
    const TSharedPtr<FJsonObject>* Textile = nullptr;
    const TSharedPtr<FJsonObject>* Silhouette = nullptr;
    FString Weave;
    if (!Root->TryGetObjectField(TEXT("textile"),Textile) || !Textile || !Textile->IsValid() ||
        !(*Textile)->TryGetStringField(TEXT("weave_type"),Weave) || Weave != TEXT("plain_sheer_nylon") ||
        !Root->TryGetObjectField(TEXT("silhouette"),Silhouette) || !Silhouette || !Silhouette->IsValid()) return false;
    double Resolution = Info.texture_resolution;
    const TSharedPtr<FJsonObject>* Export = nullptr;
    if (Root->TryGetObjectField(TEXT("export"),Export) && Export && Export->IsValid() &&
        (*Export)->HasField(TEXT("macro_resolution")) &&
        !(*Export)->TryGetNumberField(TEXT("macro_resolution"),Resolution)) return false;
    if (!FMath::IsFinite(Resolution) || Resolution < 256 || Resolution > 4096 ||
        FMath::FloorToDouble(Resolution) != Resolution) return false;

    // Nominal chart for pre-industrial plain-sheer recipes matches Blender
    // DEFAULT_RECIPE (also frozen in validation/asset-v1/black.rsk.json).
    double Circ=240, Length=600, WalesCm=20, CoursesCm=36;
    const TSharedPtr<FJsonObject>* Industrial = nullptr;
    if (Root->HasField(TEXT("industrial")))
    {
        if (!Root->TryGetObjectField(TEXT("industrial"),Industrial) || !Industrial || !Industrial->IsValid() ||
            !(*Industrial)->TryGetNumberField(TEXT("relaxed_circumference_mm"),Circ) ||
            !(*Industrial)->TryGetNumberField(TEXT("relaxed_length_mm"),Length) ||
            !(*Industrial)->TryGetNumberField(TEXT("wales_per_cm"),WalesCm) ||
            !(*Industrial)->TryGetNumberField(TEXT("courses_per_cm"),CoursesCm)) return false;
    }
    double RawStartD=0, RawEndD=0;
    if (!(*Silhouette)->TryGetNumberField(TEXT("s_start"),RawStartD) ||
        !(*Silhouette)->TryGetNumberField(TEXT("s_end"),RawEndD)) return false;
    const float RawStart=float(RawStartD), RawEnd=float(RawEndD);
    for (double V : {Circ,Length,WalesCm,CoursesCm})
        if (!FMath::IsFinite(V) || V <= 0) return false;
    if (!FMath::IsFinite(RawStart) || !FMath::IsFinite(RawEnd)) return false;
    float Start=FMath::Clamp(RawStart,0.f,.9f);
    const float EndFloor=FMath::Min(RawStart+.08f,1.f);
    const float End=FMath::Min(FMath::Max(RawEnd,EndFloor),1.f);
    bool bOpenToe=false;
    (*Silhouette)->TryGetBoolField(TEXT("open_toe"),bOpenToe);
    if (bOpenToe) Start=FMath::Max(Start,.065f);
    const float Span=End-Start;
    const double NW=Circ*WalesCm/10.0, NC=Length*CoursesCm/10.0;
    if (Span <= 0 || !(NW>0 && NW<=1000000.5 && NC>0 && NC<=1000000.5)) return false;
    // Rust rounds positive counts half away from zero; split the addition
    // to avoid rounding across the midpoint before floor.
    const auto RoundCount = [](double V)
    {
        const double I=FMath::FloorToDouble(V);
        return I + (V-I >= .5 ? 1.0 : 0.0);
    };
    const float Wales=float(RoundCount(NW)), Courses=float(RoundCount(NC))/Span;
    if (!(Wales>=1 && Wales<=1000000 && Courses>=1 && Courses<=1000000) ||
        FMath::Max(Wales,Courses)<Resolution) return false;
    // Wales is an integer, so division by five cannot land on a .5 tie.
    const double Tiles=RoundCount(double(Wales)/5.0);
    if (Tiles < 1 || FMath::Abs(5*Tiles-Wales)*100 > Wales) return false;
    Scale=FVector2f(float(Tiles),float(double(Courses)/12.0));
    return true;
}

bool CaptureNativeMaterial(const ReachinAssetsInfo& Info,
    const ReachinOpenPbrSurface& Surface, bool bHasTangents,
    FReadTexture Read, FNativeMaterialPayload& Out, FString& Error, const FString& Recipe, bool bEnableMicroNormal, bool bEnableKnitDirection)
{
    Error.Reset();
    FNativeMaterialPayload Stage;
    Stage.Surface = Surface;
    Stage.bHasTangents = bHasTangents;
    if (!ValidSurface(Surface))
    {
        Error = TEXT("Invalid material scalar/color values");
        return false;
    }
    if (!ReadMap(Info, Surface, Read, REACHIN_TEXTURE_BASE_COLOR, ENativeMap::BaseColor,
            TEXT("BaseColor"), Stage.BaseColor, Stage.Warnings, Error) ||
        !ReadMap(Info, Surface, Read, REACHIN_TEXTURE_ORM, ENativeMap::ORM,
            TEXT("ORM"), Stage.ORM, Stage.Warnings, Error))
    {
        return false;
    }
    if (bHasTangents)
    {
        if (!ReadMap(Info, Surface, Read, REACHIN_TEXTURE_NORMAL, ENativeMap::Normal,
                TEXT("Normal"), Stage.Normal, Stage.Warnings, Error))
        {
            return false;
        }
    }
    else
    {
        Stage.Warnings.Add(TEXT("Missing valid tangents: mesh normals / isotropic fallback."));
    }
    if (bEnableMicroNormal || bEnableKnitDirection)
    {
        if (!bHasTangents)
        {
            Stage.Warnings.Add(TEXT("Micro detail normal skipped: no valid tangent frame."));
        }
        else if (Info.micro_detail_resolution < 64 || Info.micro_detail_resolution > 1024)
        {
            Stage.Warnings.Add(TEXT("Micro detail normal unavailable or invalid resolution; legacy normal fallback."));
        }
        else if ((Info.micro_detail_resolution & (Info.micro_detail_resolution-1)) != 0)
        {
            // UE's generated mip path can clamp an NPOT source even when
            // the declared address state is wrap. Do not approximate a
            // periodic normal tile or silently resample its authored pixels.
            Stage.Warnings.Add(TEXT("Micro detail normal is non-power-of-two; periodic mip sampling unsupported, use legacy normal fallback."));
        }
        else
        {
            if (!ReadMap(Info, Surface, Read, REACHIN_TEXTURE_MICRO_DETAIL_NORMAL, ENativeMap::MicroNormal,
                TEXT("Micro detail normal"), Stage.MicroNormal, Stage.Warnings, Error))
                return false;
            if (Stage.MicroNormal && !ResolveMicroTileScale(Recipe, Info, Stage.MicroTileScale))
                Stage.Warnings.Add(TEXT("Micro normal uses Blender's nominal 6x6 tile, no usable plain-sheer reference period."));
        }
    }
    if (bEnableKnitDirection)
    {
        if (!Substrate::IsSubstrateEnabled())
            Stage.Warnings.Add(TEXT("Knit direction is supported only in the native Substrate path; retain existing macro/micro normals and legacy anisotropy."));
        else if (!Stage.MicroNormal)
            Stage.Warnings.Add(TEXT("Knit direction skipped: no valid matched periodic micro tile; retain existing material."));
        else if (!ReadMap(Info, Surface, Read, REACHIN_TEXTURE_MICRO_KNIT_AXIS, ENativeMap::KnitAxis,
            TEXT("Knit direction"), Stage.KnitAxis, Stage.Warnings, Error))
            return false;
        // Kind 7 is encoded in core UV axes even when ABI normal maps are DX.
        // CopyImage must not flip its G channel, and the tile must match kind 4.
    }
    if ((Info.result_flags & REACHIN_RESULT_HAS_OPTICS_V1) != 0)
    {
        if (!ReadMap(Info, Surface, Read, REACHIN_TEXTURE_OPTICS_V1, ENativeMap::Optics,
                TEXT("Optics V1"), Stage.Optics, Stage.Warnings, Error))
        {
            return false;
        }
    }
    else
    {
        Stage.Warnings.Add(TEXT("Optics V1 absent: use BaseColor A or scalar geometry_opacity."));
    }
    Out = MoveTemp(Stage);
    return true;
}

float NativeOpacityReference(TOptional<FVector3f> RGB, float BakedAlpha, float Cosine, float Beta)
{
    const float Fallback = FMath::IsFinite(BakedAlpha) ? FMath::Clamp(BakedAlpha, 0.0f, 1.0f) : 1.0f;
    if (!RGB || !FMath::IsFinite(Cosine) || !FMath::IsFinite(Beta) || Beta < 0.0f)
    {
        return Fallback;
    }
    const FVector3f V = RGB.GetValue();
    if (!Unit(V.X) || !Unit(V.Y) || !Unit(V.Z) || V.Y > V.X ||
        V.X + V.Z > OpticalPartitionLimit)
    {
        return Fallback;
    }
    if (V.X == 0) return V.Z;
    const float Path = FMath::Pow(FMath::Clamp(FMath::Abs(Cosine), OpticalMinCosine, 1.0f), -Beta);
    const float T0 = FMath::Clamp(V.Y / FMath::Max(V.X, OpticalMinCoverage), 0.0f, 1.0f);
    return FMath::Clamp(V.Z + V.X * (1 - FMath::Pow(T0, Path)), 0.0f, 1.0f);
}

namespace
{
    struct FPort
    {
        UMaterialExpression* Node = nullptr;
        int32 Index = 0;
    };

    // Use the editor's expression factory (sets owner and GUID) and direct
    // typed inputs. No reliance on translated pin-name strings for math.
    struct FGraph
    {
        UMaterial* Material = nullptr;
        UMaterialFunction* Function = nullptr;
        bool bOK = true;
        int32 Next = 0;

        template <typename T> T* Add()
        {
            const int32 Idx = Next++;
            T* N = Cast<T>(UMaterialEditingLibrary::CreateMaterialExpressionEx(
                Material, Function, T::StaticClass(), nullptr, 220 * (Idx / 8), 145 * (Idx % 8), false));
            if (!N) { bOK = false; return nullptr; }
            N->Precision = EMaterialExpressionPrecision::Full;
            return N;
        }

        void Link(FExpressionInput& Input, FPort P)
        {
            if (!P.Node) { bOK = false; return; }
            Input.Connect(P.Index, P.Node);
        }
        FPort Const(float V)
        {
            auto* N = Add<UMaterialExpressionConstant>();
            if (N) N->R = V;
            return {N};
        }
        FPort Scalar(const TCHAR* Name, float V)
        {
            auto* N = Add<UMaterialExpressionScalarParameter>();
            if (N) { N->ParameterName = FName(Name); N->DefaultValue = V; }
            return {N};
        }
        FPort Vector(const TCHAR* Name, FLinearColor V)
        {
            auto* N = Add<UMaterialExpressionVectorParameter>();
            if (N) { N->ParameterName = FName(Name); N->DefaultValue = V; }
            return {N};
        }
        FPort Texture(const TCHAR* Name, UTexture2D* Tex, FPort UV = {})
        {
            auto* N = Add<UMaterialExpressionTextureSampleParameter2D>();
            if (N)
            {
                N->ParameterName = FName(Name);
                N->Texture = Tex;
                N->SamplerType = Tex->SRGB ? SAMPLERTYPE_Color : SAMPLERTYPE_LinearColor;
                // Preserve the asset address modes, including wrap/wrap on the micro tile.
                N->SamplerSource = SSM_FromTextureAsset;
                N->ConstCoordinate = 0;
                if (UV.Node) Link(N->Coordinates,UV);
            }
            return {N};
        }
        template<typename T> FPort Binary(FPort A, FPort B)
        {
            T* N = Add<T>();
            if (N) { Link(N->A, A); Link(N->B, B); }
            return {N};
        }
        FPort Plus(FPort A, FPort B) { return Binary<UMaterialExpressionAdd>(A, B); }
        FPort Minus(FPort A, FPort B) { return Binary<UMaterialExpressionSubtract>(A, B); }
        FPort Mul(FPort A, FPort B) { return Binary<UMaterialExpressionMultiply>(A, B); }
        FPort Div(FPort A, FPort B) { return Binary<UMaterialExpressionDivide>(A, B); }
        FPort Max(FPort A, FPort B) { return Binary<UMaterialExpressionMax>(A, B); }
        FPort Dot(FPort A, FPort B) { return Binary<UMaterialExpressionDotProduct>(A, B); }
        FPort Cross(FPort A, FPort B) { return Binary<UMaterialExpressionCrossProduct>(A,B); }
        FPort Const2(float X,float Y)
        {
            auto* N=Add<UMaterialExpressionConstant2Vector>();
            if (N) { N->R=X; N->G=Y; }
            return {N};
        }
        FPort Const3(float X,float Y,float Z)
        {
            auto* N=Add<UMaterialExpressionConstant3Vector>();
            if (N) N->Constant=FLinearColor(X,Y,Z,1);
            return {N};
        }
        FPort UV0()
        {
            auto* N=Add<UMaterialExpressionTextureCoordinate>();
            if (N) N->CoordinateIndex=0;
            return {N};
        }
        FPort Abs(FPort P)
        {
            auto* N = Add<UMaterialExpressionAbs>();
            if (N) Link(N->Input, P);
            return {N};
        }
        FPort Normalize(FPort P)
        {
            auto* N = Add<UMaterialExpressionNormalize>();
            if (N) Link(N->VectorInput, P);
            return {N};
        }
        FPort Sqrt(FPort P)
        {
            auto* N=Add<UMaterialExpressionSquareRoot>();
            if (N) Link(N->Input,P);
            return {N};
        }
        FPort World(FPort P)
        {
            auto* N=Add<UMaterialExpressionTransform>();
            if (N)
            {
                N->TransformSourceType=TRANSFORMSOURCE_Tangent;
                N->TransformType=TRANSFORM_World;
                Link(N->Input,P);
            }
            return {N};
        }
        FPort Clamp(FPort V, FPort Low, FPort High)
        {
            auto* N = Add<UMaterialExpressionClamp>();
            if (N) { Link(N->Input, V); Link(N->Min, Low); Link(N->Max, High); }
            return {N};
        }
        FPort Pow(FPort Base, FPort Exponent)
        {
            auto* N = Add<UMaterialExpressionPower>();
            if (N) { Link(N->Base, Base); Link(N->Exponent, Exponent); }
            return {N};
        }
        FPort Lerp(FPort A, FPort B, FPort T)
        {
            auto* N = Add<UMaterialExpressionLinearInterpolate>();
            if (N) { Link(N->A, A); Link(N->B, B); Link(N->Alpha, T); }
            return {N};
        }
        FPort If(FPort A, FPort B, FPort Greater, FPort Equal, FPort Less)
        {
            auto* N = Add<UMaterialExpressionIf>();
            if (N)
            {
                N->EqualsThreshold = 0.0f;
                Link(N->A, A); Link(N->B, B);
                Link(N->AGreaterThanB, Greater); Link(N->AEqualsB, Equal); Link(N->ALessThanB, Less);
            }
            return {N};
        }
        FPort Mask(FPort Input, bool R, bool G, bool B)
        {
            auto* N = Add<UMaterialExpressionComponentMask>();
            if (N) { Link(N->Input, Input); N->R=R; N->G=G; N->B=B; N->A=false; }
            return {N};
        }
        FPort FunctionInput(const TCHAR* Name, EFunctionInputType Type, int32 Priority)
        {
            auto* N = Add<UMaterialExpressionFunctionInput>();
            if (N)
            {
                N->InputName = FName(Name);
                N->InputType = Type;
                N->SortPriority = Priority;
                N->bUsePreviewValueAsDefault = false;
                N->ConditionallyGenerateId(true);
            }
            return {N};
        }
        bool FunctionOutput(const TCHAR* Name, FPort Value)
        {
            auto* N = Add<UMaterialExpressionFunctionOutput>();
            if (!N) return false;
            N->OutputName = FName(Name);
            N->SortPriority = 0;
            N->ConditionallyGenerateId(true);
            Link(N->A, Value);
            return bOK;
        }
    };

    bool BuildOpticsFunction(UMaterialFunction* Function)
    {
        FGraph G{nullptr, Function};
        const FPort RGB = G.FunctionInput(TEXT("OpticsRGB"), FunctionInput_Vector3, 0);
        const FPort Alpha = G.FunctionInput(TEXT("BakedAlpha"), FunctionInput_Scalar, 1);
        const FPort Cos = G.FunctionInput(TEXT("GeometryNdotV"), FunctionInput_Scalar, 2);
        const FPort Beta = G.FunctionInput(TEXT("FresnelBeta"), FunctionInput_Scalar, 3);
        const FPort R = G.Mask(RGB, true,false,false);
        const FPort T = G.Mask(RGB, false,true,false);
        const FPort B = G.Mask(RGB, false,false,true);
        const FPort Zero = G.Const(0), One = G.Const(1);
        const FPort Fallback = G.Clamp(Alpha, Zero, One);
        const FPort BoundedCos = G.Clamp(G.Abs(Cos), G.Const(OpticalMinCosine), One);
        const FPort Path = G.Pow(BoundedCos, G.Mul(Beta,G.Const(-1)));
        const FPort T0 = G.Clamp(G.Div(T,G.Max(R,G.Const(OpticalMinCoverage))),Zero,One);
        // Explicit zero guard avoids an engine pow(0,p) approximation.
        const FPort YarnT = G.If(T0,Zero,G.Pow(T0,Path),Zero,Zero);
        const FPort Raw = G.Clamp(G.Plus(B,G.Mul(R,G.Minus(One,YarnT))),Zero,One);
        const FPort Opacity = G.If(R,Zero,Raw,B,B);

        // Match core guards using full precision native compare. ABI texture
        // samples and normalized geometry directions are finite in this path.
        auto InvalidRange = [&](FPort V)
        {
            return G.Max(G.If(V,Zero,Zero,Zero,One), G.If(V,One,One,Zero,Zero));
        };
        FPort Invalid = G.Max(InvalidRange(R),G.Max(InvalidRange(T),InvalidRange(B)));
        Invalid = G.Max(Invalid,G.If(T,R,One,Zero,Zero));
        Invalid = G.Max(Invalid,G.If(G.Plus(R,B),G.Const(OpticalPartitionLimit),One,Zero,Zero));
        Invalid = G.Max(Invalid,G.If(Beta,Zero,Zero,Zero,One));
        if (!G.FunctionOutput(TEXT("Opacity"),G.If(Invalid,Zero,Fallback,Opacity,Fallback)))
            return false;
        UMaterialEditingLibrary::UpdateMaterialFunction(Function);
        return G.bOK;
    }

    FPort CallOptics(FGraph& G, UMaterialFunction* Fun, FPort RGB, FPort Alpha, FPort Beta)
    {
        FPort VN{G.Add<UMaterialExpressionVertexNormalWS>()};
        FPort CV{G.Add<UMaterialExpressionCameraVectorWS>()};
        const FPort Cos = G.Dot(G.Normalize(VN), G.Normalize(CV));
        auto* Call = G.Add<UMaterialExpressionMaterialFunctionCall>();
        if (!Call || !Call->SetMaterialFunction(Fun)) { G.bOK=false; return {}; }
        const TMap<FName,FPort> Values{
            {FName(TEXT("OpticsRGB")),RGB}, {FName(TEXT("BakedAlpha")),Alpha},
            {FName(TEXT("GeometryNdotV")),Cos}, {FName(TEXT("FresnelBeta")),Beta}};
        int32 Connected=0;
        for (FFunctionExpressionInput& Pin : Call->FunctionInputs)
        {
            const FPort* Value = Pin.ExpressionInput ?
                Values.Find(Pin.ExpressionInput->InputName) : nullptr;
            if (!Value) { G.bOK=false; continue; }
            G.Link(Pin.Input,*Value);
            ++Connected;
        }
        if (Connected != 4 || Call->FunctionOutputs.Num() != 1) G.bOK=false;
        return {Call,0};
    }

    FPort MicroCoordinates(FGraph& G,FPort TopLeftUV,FVector2f Tile)
    {
        // Site #68 reflected the mesh UV to top-left. Tile in bottom-left,
        // then reflect back into the wrapped texture. Keep the subtraction
        // before scaling to avoid cancellation near v=1 on dense axial tiles.
        const FPort CoreUV=G.Plus(G.Mul(TopLeftUV,G.Const2(1,-1)),G.Const2(0,1));
        return G.Plus(G.Mul(CoreUV,G.Const2(Tile.X,-Tile.Y)),G.Const2(0,1));
    }

    FPort UnitOrSurface(FGraph& G, FPort Value, FPort Surface)
    {
        return G.Normalize(G.If(G.Dot(Value,Value),G.Const(1e-8f),Value,Surface,Surface));
    }

    bool BuildLayeredNormalsFunction(UMaterialFunction* Function)
    {
        FGraph G{nullptr,Function};
        // Both normals are tangent-space vectors in UE's actual mesh frame.
        // The shortest-arc rotation is orthogonally equivariant, including
        // mirrored tangent frames; the host applies the mesh bitangent sign.
        const FPort Surface=G.Const3(0,0,1);
        const FPort Baked=UnitOrSurface(G,G.FunctionInput(TEXT("Baked"),FunctionInput_Vector3,0),Surface);
        const FPort Encoded=G.FunctionInput(TEXT("MicroRGB"),FunctionInput_Vector3,1);
        const FPort Raw=G.Minus(G.Mul(Encoded,G.Const(2)),G.Const(1));
        // Blender tangent Normal Map strength scales XY and mixes Z to one
        // before normalization, not after normalizing the encoded texel.
        const FPort Detail=UnitOrSurface(G,G.Lerp(Surface,Raw,G.Const(.35f)),Surface);
        const FPort Axis=G.Cross(Surface,Baked), Cosine=G.Dot(Surface,Baked);
        const FPort First=G.Cross(Axis,Detail), Second=G.Cross(Axis,First);
        const FPort Rotated=G.Plus(G.Plus(Detail,First),G.Div(Second,
            G.Max(G.Plus(G.Const(1),Cosine),G.Const(1e-5f))));
        const FPort Valid=G.If(Cosine,G.Const(-.99999f),Rotated,Baked,Baked);
        if (!G.FunctionOutput(TEXT("Normal"),UnitOrSurface(G,Valid,Surface))) return false;
        UMaterialEditingLibrary::UpdateMaterialFunction(Function);
        return G.bOK;
    }

    FPort CallLayeredNormals(FGraph& G, UMaterialFunction* Fun, FPort Baked, FPort MicroRGB)
    {
        auto* Call=G.Add<UMaterialExpressionMaterialFunctionCall>();
        if (!Call || !Call->SetMaterialFunction(Fun)) { G.bOK=false; return {}; }
        int32 Connected=0;
        for (FFunctionExpressionInput& Pin:Call->FunctionInputs)
        {
            if (!Pin.ExpressionInput) { G.bOK=false; continue; }
            if (Pin.ExpressionInput->InputName==TEXT("Baked")) G.Link(Pin.Input,Baked);
            else if (Pin.ExpressionInput->InputName==TEXT("MicroRGB")) G.Link(Pin.Input,MicroRGB);
            else { G.bOK=false; continue; }
            ++Connected;
        }
        if (Connected!=2 || Call->FunctionOutputs.Num()!=1) G.bOK=false;
        return {Call,0};
    }

    struct FKnitFrame
    {
        FPort Tangent;
        FPort Anisotropy;
    };

    FKnitFrame KnitWorldFrame(FGraph& G,FPort RGB,FPort ShadingNormal,FPort BaseAnisotropy)
    {
        const FPort Zero=G.Const(0), One=G.Const(1), Half=G.Const(.5f);
        const FPort X=G.Const3(1,0,0), Y=G.Const3(0,1,0), Z=G.Const3(0,0,1);
        const FPort Eps=G.Const(1e-6f), Eps2=G.Const(1e-8f);
        const auto Nonzero=[&](FPort V){return G.If(G.Dot(V,V),Eps2,One,Zero,Zero);};
        const auto Project=[&](FPort V,FPort N){return G.Minus(V,G.Mul(N,G.Dot(V,N)));};

        // Sample/interpolate the signed coverage-weighted double-angle moments
        // first, not a decoded angle or vector. B is only an empty-coverage guard.
        const FPort Moment=G.Div(G.Minus(G.Mul(G.Mask(RGB,true,true,false),G.Const(255)),
            G.Const(128)),G.Const(127));
        const FPort MomentLength=G.Sqrt(G.Max(G.Dot(Moment,Moment),Zero));
        const FPort Cos2=G.Clamp(G.Div(G.Mask(Moment,true,false,false),G.Max(MomentLength,Eps)),
            G.Const(-1),One);
        const FPort U=G.Sqrt(G.Max(G.Mul(G.Plus(One,Cos2),Half),Zero));
        const FPort VSign=G.If(G.Mask(Moment,false,true,false),Zero,One,One,G.Const(-1));
        const FPort V=G.Mul(VSign,G.Sqrt(G.Max(G.Mul(G.Minus(One,Cos2),Half),Zero)));

        // UE supplies the actual signed tangent basis. Never reconstruct a
        // bitangent as an unsigned cross without measuring its native parity.
        const FPort RawN=G.World(Z), RawT=G.World(X), RawB=G.World(Y);
        const FPort N=UnitOrSurface(G,RawN,Z);
        const FPort TP=Project(RawT,N), T=UnitOrSurface(G,TP,X);
        const FPort BP=G.Cross(N,T), BU=UnitOrSurface(G,BP,Y);
        const FPort Parity=G.Dot(BU,RawB);
        const FPort B=G.Mul(BU,G.If(Parity,Zero,One,One,G.Const(-1)));
        // Core +V is the opposite of the UE top-left UV's +V. The signed
        // bitangent already carries mirrored UV parity; reflect V only once.
        const FPort Axis=G.Minus(G.Mul(T,U),G.Mul(B,V));
        const FPort Projected=Project(Axis,ShadingNormal);
        const FPort Fallback=G.Normalize(G.Cross(ShadingNormal,
            G.If(G.Abs(G.Dot(ShadingNormal,X)),G.Const(.9f),Y,X,X)));
        FPort Valid=G.Mul(Nonzero(RawN),G.Mul(Nonzero(TP),Nonzero(BP)));
        Valid=G.Mul(Valid,G.If(G.Abs(Parity),Eps,One,Zero,Zero));
        Valid=G.Mul(Valid,G.If(MomentLength,Eps,One,Zero,Zero));
        Valid=G.Mul(Valid,G.If(G.Mask(RGB,false,false,true),Zero,One,Zero,Zero));
        Valid=G.Mul(Valid,Nonzero(Projected));
        const FPort AxisWorld=G.Normalize(G.If(Valid,Zero,Projected,Fallback,Fallback));
        const FPort Amount=G.Clamp(G.Mul(G.Mul(MomentLength,BaseAnisotropy),Valid),Zero,One);
        return {AxisWorld,Amount};
    }

    bool DistinctTargets(const FNativeMaterialStage& S)
    {
        TSet<const UObject*> Seen;
        const UObject* Objects[]{S.OpticsFunction,S.Master,S.Instance,S.BaseColor,S.Normal,S.ORM,S.Optics,S.MicroNormal,S.LayeredNormalsFunction,S.KnitAxis};
        for (const UObject* O : Objects)
        {
            if (!O) continue;
            if (!NewBuildTarget(O, S.bAllowUnregisteredPackages) || Seen.Contains(O)) return false;
            Seen.Add(O);
        }
        return true;
    }
    FLinearColor Color(const float (&RGB)[3], float A=1.0f) { return FLinearColor(RGB[0],RGB[1],RGB[2],A); }
    float DielectricF0(const ReachinOpenPbrSurface& M)
    {
        const float R=(M.specular_ior-1.0f)/(M.specular_ior+1.0f);
        return M.specular_weight*R*R;
    }
}

#if WITH_DEV_AUTOMATION_TESTS
bool BuildMicroSamplingProbeForTest(UMaterial* Mat,UTexture2D* Texture,
    const FNativeImage& Data,FVector2f Tile,FString& Error)
{
    if (!NewBuildTarget(Mat,false) || Data.Width<64 || Data.Width>1024 ||
        (Data.Width & (Data.Width-1)) != 0 ||
        !InitTexture(TOptional<FNativeImage>(Data),Texture,false,true))
    {
        Error=TEXT("Could not initialize micro sampling fixture");
        return false;
    }
    UTexture2D* Textures[]{Texture};
    if (!FinishNativeTextures(MakeArrayView(Textures),Error)) return false;
    Mat->SetShadingModel(MSM_Unlit);
    Mat->BlendMode=BLEND_Opaque;
    FGraph G{Mat,nullptr};
    const FPort UV=G.Mask(G.Vector(TEXT("ProbeUV"),FLinearColor(0,0,0,1)),true,true,false);
    const FPort Sample=G.Texture(TEXT("ProbeMicro"),Texture,MicroCoordinates(G,UV,Tile));
    G.Link(Mat->GetEditorOnlyData()->EmissiveColor,Sample);
    if (!G.bOK) return false;
    const auto Errors=UMaterialEditingLibrary::RecompileMaterial(Mat);
    const FMaterialResource* Resource=Mat->GetMaterialResource(GMaxRHIShaderPlatform);
    if (!Errors.IsEmpty() || !Resource || !Resource->GetGameThreadShaderMap() || !Resource->IsGameThreadShaderMapComplete())
    {
        Error=TEXT("Micro sampling probe compile failed: ")+FString::Join(Errors,TEXT("\n"));
        return false;
    }
    return true;
}

bool BuildKnitWorldProbeForTest(UMaterial* Mat,UTexture2D* Texture,
    const FNativeImage& Data,FVector2f Tile,FString& Error)
{
    if (!NewBuildTarget(Mat,false) || Data.bSRGB || Data.Width<64 || Data.Width>1024 ||
        (Data.Width & (Data.Width-1))!=0 || !InitTexture(TOptional<FNativeImage>(Data),Texture,false,true))
    {
        Error=TEXT("Could not initialize native knit world fixture");
        return false;
    }
    UTexture2D* Textures[]{Texture};
    if (!FinishNativeTextures(MakeArrayView(Textures),Error)) return false;
    Mat->SetShadingModel(MSM_Unlit);
    Mat->BlendMode=BLEND_Opaque;
    Mat->TwoSided=true;
    Mat->bTangentSpaceNormal=false;
    FGraph G{Mat,nullptr};
    const FPort Sample=G.Texture(TEXT("ProbeKnit"),Texture,MicroCoordinates(G,G.UV0(),Tile));
    const FPort N=G.Normalize(G.World(G.Vector(TEXT("ProbeNormal"),FLinearColor(0,0,1,1))));
    const FKnitFrame Frame=KnitWorldFrame(G,Sample,N,G.Scalar(TEXT("ProbeAnisotropy"),.8f));
    const FPort Side{G.Add<UMaterialExpressionTwoSidedSign>()};
    const FPort AxisRGB=G.Plus(G.Mul(G.Mul(Frame.Tangent,Side),G.Const(.5f)),G.Const(.5f));
    const FPort NormalRGB=G.Plus(G.Mul(G.Mul(N,Side),G.Const(.5f)),G.Const(.5f));
    const FPort View=G.Scalar(TEXT("ProbeView"),0);
    const FPort Result=G.If(View,G.Const(1),NormalRGB,G.Mul(Frame.Anisotropy,G.Const3(1,1,1)),AxisRGB);
    G.Link(Mat->GetEditorOnlyData()->EmissiveColor,Result);
    if (!G.bOK) return false;
    const auto Errors=UMaterialEditingLibrary::RecompileMaterial(Mat);
    const FMaterialResource* Resource=Mat->GetMaterialResource(GMaxRHIShaderPlatform);
    if (!Errors.IsEmpty() || !Resource || !Resource->GetGameThreadShaderMap() || !Resource->IsGameThreadShaderMapComplete())
    {
        Error=TEXT("Knit world probe compile failed: ")+FString::Join(Errors,TEXT("\n"));
        return false;
    }
    return true;
}
#endif

bool BuildNativeMaterialStage(const FNativeMaterialPayload& P,
    const FNativeMaterialStage& S, FNativeMaterialReceipt& OutReceipt, FString& Error)
{
    Error.Reset();
    if (!ValidSurface(P.Surface) || !DistinctTargets(S) ||
        !S.Master || !S.Instance || !S.Master->GetExpressionCollection().Expressions.IsEmpty() ||
        S.Instance->Parent != nullptr ||
        (P.Optics.IsSet() != (S.OpticsFunction != nullptr)) ||
        (S.OpticsFunction && !S.OpticsFunction->GetExpressionCollection().Expressions.IsEmpty()) ||
        ((P.Normal.IsSet() || P.MicroNormal.IsSet()) && !P.bHasTangents) ||
        (P.MicroNormal.IsSet() != (S.LayeredNormalsFunction != nullptr)) ||
        (P.KnitAxis && (!P.MicroNormal || !P.bHasTangents || !Substrate::IsSubstrateEnabled())) ||
        (S.LayeredNormalsFunction && !S.LayeredNormalsFunction->GetExpressionCollection().Expressions.IsEmpty()))
    {
        Error = TEXT("Expected new, distinct unregistered staging assets and valid material payload");
        return false;
    }
    auto ValidateTarget = [](const TOptional<FNativeImage>& Data,
                             const UTexture2D* Tex, bool bSRGB)
    {
        if (!Data.IsSet()) return Tex == nullptr;
        return Tex && !Tex->Source.IsValid() && PreparedImageValid(Data.GetValue()) &&
            Data->bSRGB == bSRGB;
    };
    if (!ValidateTarget(P.BaseColor,S.BaseColor,true) || !ValidateTarget(P.ORM,S.ORM,false) ||
        !ValidateTarget(P.Normal,S.Normal,false) || !ValidateTarget(P.Optics,S.Optics,false) ||
        !ValidateTarget(P.MicroNormal,S.MicroNormal,false) || !ValidateTarget(P.KnitAxis,S.KnitAxis,false) ||
        (P.KnitAxis && P.KnitAxis->Width!=P.MicroNormal->Width) ||
        (P.MicroNormal && (P.MicroNormal->Width<64 || P.MicroNormal->Width>1024 ||
            (P.MicroNormal->Width & (P.MicroNormal->Width-1)) != 0 ||
            !FMath::IsFinite(P.MicroTileScale.X) || !FMath::IsFinite(P.MicroTileScale.Y) ||
            P.MicroTileScale.X<1 || P.MicroTileScale.X>200000 ||
            P.MicroTileScale.Y<=0 || P.MicroTileScale.Y>100000)) ||
        (P.Optics && (P.Optics->Width < 256 || P.Optics->Width > 1024 ||
            !FMath::IsFinite(P.Surface.stocking_ext.fresnel_beta) ||
            P.Surface.stocking_ext.fresnel_beta < 0.0f)))
    {
        Error=TEXT("Invalid staging texture set");
        return false;
    }

    // A no-renderer commandlet returns an empty material compile error list;
    // do not treat that as a successful shader compilation.
    if (!FApp::CanEverRender())
    {
        Error=TEXT("Native material shader compilation requires a rendering-enabled editor");
        return false;
    }
    FNativeMaterialReceipt Receipt;
    Receipt.Limitations=P.Warnings;
    if (!InitTexture(P.BaseColor,S.BaseColor,S.bAllowUnregisteredPackages) ||
        !InitTexture(P.Normal,S.Normal,S.bAllowUnregisteredPackages) ||
        !InitTexture(P.ORM,S.ORM,S.bAllowUnregisteredPackages) ||
        !InitTexture(P.Optics,S.Optics,S.bAllowUnregisteredPackages) ||
        !InitTexture(P.MicroNormal,S.MicroNormal,S.bAllowUnregisteredPackages,true) ||
        !InitTexture(P.KnitAxis,S.KnitAxis,S.bAllowUnregisteredPackages,true))
    {
        Error=TEXT("Could not initialize a staging texture");
        return false;
    }
    UTexture2D* Textures[]{S.BaseColor,S.Normal,S.ORM,S.Optics,S.MicroNormal,S.KnitAxis};
    if (!FinishNativeTextures(MakeArrayView(Textures), Error, S.bAllowUnregisteredPackages))
        return false;
    if (S.OpticsFunction && !BuildOpticsFunction(S.OpticsFunction))
    {
        Error=TEXT("Could not build the native angular-opacity function");
        return false;
    }

    if (S.LayeredNormalsFunction && !BuildLayeredNormalsFunction(S.LayeredNormalsFunction))
    {
        Error=TEXT("Could not build the native layered-normal function");
        return false;
    }

    const ReachinOpenPbrSurface& M=P.Surface;
    UMaterial* Mat=S.Master;
    Mat->MaterialDomain=MD_Surface;
    Mat->BlendMode=BLEND_Translucent;
    Mat->TwoSided=true;
    Mat->bTangentSpaceNormal=S.KnitAxis==nullptr;
    Mat->TranslucencyLightingMode=TLM_SurfacePerPixelLighting;
    Mat->bUseMaterialAttributes=false;
    UMaterialEditorOnlyData* Root=Mat->GetEditorOnlyData();
    if (!Root) { Error=TEXT("Expected editor material data"); return false; }

    FGraph G{Mat,nullptr};
    const FPort Base=S.BaseColor ? G.Texture(TEXT("Reachin_BaseColor"),S.BaseColor) :
        G.Vector(TEXT("Reachin_BaseColorFallback"),Color(M.base_color));
    const FPort Alpha=S.BaseColor ? FPort{Base.Node,4} :
        G.Scalar(TEXT("Reachin_OpacityFallback"),M.geometry_opacity);
    FPort Opacity=G.Clamp(Alpha,G.Const(0),G.Const(1));
    if (S.Optics)
    {
        const FPort RGB=G.Texture(TEXT("Reachin_OpticsV1"),S.Optics);
        Opacity=CallOptics(G,S.OpticsFunction,RGB,Opacity,
            G.Scalar(TEXT("Reachin_FresnelBeta"),M.stocking_ext.fresnel_beta));
        Receipt.Opacity=TEXT("OpticsV1 replaces alpha; guarded baked fallback");
    }
    else
    {
        Receipt.Opacity=S.BaseColor ? TEXT("Baked alpha only") : TEXT("Scalar geometry opacity only");
    }
    FPort Roughness, Metallic;
    if (S.ORM)
    {
        const FPort ORM=G.Texture(TEXT("Reachin_ORM"),S.ORM);
        G.Link(Root->AmbientOcclusion,{ORM.Node,1});
        Roughness={ORM.Node,2};
        Metallic={ORM.Node,3};
    }
    else
    {
        Roughness=G.Scalar(TEXT("Reachin_RoughnessFallback"),M.specular_roughness);
        Metallic=G.Scalar(TEXT("Reachin_MetalnessFallback"),M.base_metalness);
    }
    FPort Normal;
    if (S.Normal)
    {
        const FPort Encoded=G.Texture(TEXT("Reachin_Normal"),S.Normal);
        // Normal is already DX-style in the copied image. Decode its linear
        // RGB once; no texture-level flip or additional UV/tangent operation.
        Normal=G.Normalize(G.Minus(G.Mul(Encoded,G.Const(2)),G.Const(1)));
        Receipt.Normal=TEXT("macro normal in UE DX tangent frame");
    }
    else
    {
        Receipt.Normal=TEXT("Mesh normal; no normal map");
    }
    FPort TiledUV;
    if (S.MicroNormal)
    {
        const float U=P.MicroTileScale.X, V=P.MicroTileScale.Y;
        TiledUV=MicroCoordinates(G,G.UV0(),P.MicroTileScale);
        const FPort Micro=G.Texture(TEXT("Reachin_MicroNormal"),S.MicroNormal,TiledUV);
        const FPort Baked=Normal.Node ? Normal : G.Const3(0,0,1);
        Normal=CallLayeredNormals(G,S.LayeredNormalsFunction,Baked,Micro);
        Receipt.Normal=FString::Printf(TEXT("%s in UE DX tangent frame (micro tile %.7g x %.7g, strength .35)"),
            S.Normal ? TEXT("Layered macro + micro normal") : TEXT("Micro normal only"),U,V);
        Receipt.Limitations.Add(TEXT("Micro detail uses linear, wrap/wrap, trilinear averaged mip sampling; host filtering/temporal appearance and GPU cost require separate scene validation."));
    }
    const float F0=DielectricF0(M);
    FPort Aniso=G.Scalar(TEXT("Reachin_Anisotropy"),
        P.bHasTangents ? M.specular_roughness_anisotropy : 0.0f);
    FPort KnitTangent;
    if (S.KnitAxis)
    {
        const FPort Sample=G.Texture(TEXT("Reachin_KnitAxis"),S.KnitAxis,TiledUV);
        // Preserve the existing layered tangent normal, expressed in the
        // world space now required for the explicit Slab tangent. Substrate
        // only applies TwoSidedSign automatically for tangent-space materials.
        const FPort WorldNormal=G.Normalize(G.World(Normal));
        const FKnitFrame Frame=KnitWorldFrame(G,Sample,WorldNormal,Aniso);
        const FPort Side{G.Add<UMaterialExpressionTwoSidedSign>()};
        Normal=G.Mul(WorldNormal,Side);
        KnitTangent=G.Mul(Frame.Tangent,Side);
        Aniso=Frame.Anisotropy;
        Receipt.Limitations.Add(TEXT("Knit direction: nominal coverage-weighted double-angle line field on the same periodic tile; signed UE world tangent basis, zero coherence/coverage/invalid frame gives zero anisotropy. No strain-resolved yarn field or calibrated lobe equivalence."));
    }

    if (Substrate::IsSubstrateEnabled())
    {
        // Native slab + weight, not a custom micro-fiber shader. Coat's
        // weight and roughness map to its secondary GGX lobe, not a physical
        // second interface. Substrate blendable GBuffer may ignore the
        // second lobe or fuzz roughness. The report discloses this explicitly.
        Mat->bIsThinSurface=true;
        auto* Slab=G.Add<UMaterialExpressionSubstrateSlabBSDF>();
        auto* Weight=G.Add<UMaterialExpressionSubstrateWeight>();
        if (!Slab || !Weight) { Error=TEXT("Could not create native Substrate graph"); return false; }
        const FPort Diffuse=G.Mul(Base,G.Minus(G.Const(1),Metallic));
        const FPort Dielectric=G.Vector(TEXT("Reachin_DielectricF0"),
            FLinearColor(F0*M.specular_color[0],F0*M.specular_color[1],F0*M.specular_color[2],1));
        G.Link(Slab->DiffuseAlbedo,Diffuse);
        G.Link(Slab->F0,G.Lerp(Dielectric,Base,Metallic));
        G.Link(Slab->Roughness,Roughness);
        G.Link(Slab->Anisotropy,Aniso);
        if (KnitTangent.Node) G.Link(Slab->Tangent,KnitTangent);
        if (Normal.Node) G.Link(Slab->Normal,Normal);
        G.Link(Slab->FuzzAmount,G.Scalar(TEXT("Reachin_SheenWeight"),M.fuzz_weight));
        G.Link(Slab->FuzzColor,G.Vector(TEXT("Reachin_SheenColor"),Color(M.fuzz_color)));
        G.Link(Slab->FuzzRoughness,G.Scalar(TEXT("Reachin_SheenRoughness"),M.fuzz_roughness));
        G.Link(Slab->SecondRoughnessWeight,G.Scalar(TEXT("Reachin_ApproxCoatWeight"),M.coat_weight));
        G.Link(Slab->SecondRoughness,G.Scalar(TEXT("Reachin_ApproxCoatRoughness"),M.coat_roughness));
        G.Link(Weight->A,{Slab});
        G.Link(Weight->Weight,Opacity);
        G.Link(Root->FrontMaterial,{Weight});
        Receipt.Shading=TEXT("Substrate thin Slab+Weight, native sheen and approximate secondary lobe");
        Receipt.Limitations.Add(TEXT("Coat maps to second roughness lobe, not layered OpenPBR coat; blendable GBuffer can omit lobe / fuzz roughness."));
    }
    else
    {
        Mat->SetShadingModel(MSM_DefaultLit);
        G.Link(Root->BaseColor,Base);
        G.Link(Root->Roughness,Roughness);
        G.Link(Root->Metallic,Metallic);
        G.Link(Root->Specular,G.Scalar(TEXT("Reachin_ApproxSpecular"),FMath::Clamp(F0/0.08f,0.0f,1.0f)));
        G.Link(Root->Anisotropy,Aniso);
        if (Normal.Node) G.Link(Root->Normal,Normal);
        G.Link(Root->Opacity,Opacity);
        Receipt.Shading=TEXT("Non-Substrate Default Lit translucent");
        Receipt.Limitations.Add(TEXT("Fallback lacks native sheen and coat, RGB specular tint and arbitrary high IOR; no project setting changed."));
    }

    Receipt.Limitations.Add(TEXT("No separate geometry_opacity multiplier: baked alpha or Optics V1 is final coverage. No repeated stretch or denier attenuation."));
    Receipt.Limitations.Add(S.MicroNormal ?
        TEXT("Unsupported: physical yarn directional scattering; exact OpenPBR base diffuse roughness, coat tint/IOR/anisotropy/darkening, bump/displacement and dynamic deformation. ORM AO may be ignored by translucent host; no fake darkening.") :
        TEXT("Unsupported: physical yarn directional scattering; exact OpenPBR base diffuse roughness, coat tint/IOR/anisotropy/darkening; advanced micro normal/tiling, bump/displacement and dynamic deformation. ORM AO may be ignored by translucent host; no fake darkening."));
    Receipt.Limitations.Add(S.MicroNormal ?
        TEXT("Native transparency and anisotropy are host approximations; mesh section/object sort still applies. Base, macro-normal, ORM and Optics reference textures use uncompressed single-mip sampling; minification/production filtered mip behavior is unverified. No true layered transmittance or calibrated visual equivalence claimed.") :
        TEXT("Native transparency and anisotropy are host approximations; mesh section/object sort still applies. Reference textures use uncompressed single-mip sampling; minification/production filtered mip behavior is unverified. No true layered transmittance or calibrated visual equivalence claimed."));
    if (M.base_weight != 1.0f)
        Receipt.Limitations.Add(TEXT("Nonunit OpenPBR base_weight is stored but not multiplied into the already baked base texture."));
    if (!G.bOK)
    {
        Error=TEXT("Native graph construction failed before publication");
        return false;
    }
    UMaterialEditingLibrary::LayoutMaterialExpressions(Mat);
    const TArray<FString> Errors=UMaterialEditingLibrary::RecompileMaterial(Mat);
    if (!Errors.IsEmpty())
    {
        Error=TEXT("UE material compile errors: ") + FString::Join(Errors,TEXT("\n"));
        return false;
    }
    const FMaterialResource* Resource=Mat->GetMaterialResource(GMaxRHIShaderPlatform);
    if (!Resource || !Resource->GetGameThreadShaderMap() || !Resource->IsGameThreadShaderMapComplete())
    {
        Error=TEXT("Native material has no complete shader map for the active RHI.");
        return false;
    }
    UMaterialEditingLibrary::SetMaterialInstanceParent(S.Instance,Mat);
    if (S.Instance->Parent != Mat)
    {
        Error=TEXT("Material instance parent failed to bind");
        return false;
    }
    OutReceipt=MoveTemp(Receipt);
    return true;
}
}
