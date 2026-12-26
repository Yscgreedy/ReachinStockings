#include "ReachinNativeMaterial.h"

#include "Engine/Texture2D.h"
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

    bool ValidImage(const ReachinImageView& V, const ReachinAssetsInfo& Info,
                   ENativeMap Kind, const ReachinOpenPbrSurface& Surface)
    {
        const bool bOptics = Kind == ENativeMap::Optics;
        const uint32 ExpectedChannels = bOptics ? 3u : 4u;
        const uint32 ExpectedSpace = Kind == ENativeMap::BaseColor ?
            REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A : REACHIN_COLORSPACE_LINEAR;
        if (!V.data || V.width == 0 || V.width > 4096 || V.height != V.width ||
            V.width != Info.texture_resolution || V.channels != ExpectedChannels ||
            V.color_space != ExpectedSpace ||
            V.byte_len != size_t(V.width) * V.height * ExpectedChannels)
        {
            return false;
        }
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
        const bool bFlipGreen = Kind == ENativeMap::Normal &&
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
        if (Status == REACHIN_STATUS_NOT_AVAILABLE)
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
    bool InitTexture(const TOptional<FNativeImage>& Data, UTexture2D* Texture, bool bUnregistered)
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
        Texture->MipGenSettings = TMGS_NoMipmaps;
        Texture->AddressX = TA_Wrap;
        Texture->AddressY = TA_Clamp;
        Texture->Filter = TF_Bilinear;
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

bool CaptureNativeMaterial(const ReachinAssetsInfo& Info,
    const ReachinOpenPbrSurface& Surface, bool bHasTangents,
    FReadTexture Read, FNativeMaterialPayload& Out, FString& Error)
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
        FPort Texture(const TCHAR* Name, UTexture2D* Tex)
        {
            auto* N = Add<UMaterialExpressionTextureSampleParameter2D>();
            if (N)
            {
                N->ParameterName = FName(Name);
                N->Texture = Tex;
                N->SamplerType = Tex->SRGB ? SAMPLERTYPE_Color : SAMPLERTYPE_LinearColor;
                // Texture asset's UWrap/VClamp, not a shared-wrap override.
                N->SamplerSource = SSM_FromTextureAsset;
                N->ConstCoordinate = 0;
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

    bool DistinctTargets(const FNativeMaterialStage& S)
    {
        TSet<const UObject*> Seen;
        const UObject* Objects[]{S.OpticsFunction,S.Master,S.Instance,S.BaseColor,S.Normal,S.ORM,S.Optics};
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

bool BuildNativeMaterialStage(const FNativeMaterialPayload& P,
    const FNativeMaterialStage& S, FNativeMaterialReceipt& OutReceipt, FString& Error)
{
    Error.Reset();
    if (!ValidSurface(P.Surface) || !DistinctTargets(S) ||
        !S.Master || !S.Instance || !S.Master->GetExpressionCollection().Expressions.IsEmpty() ||
        S.Instance->Parent != nullptr ||
        (P.Optics.IsSet() != (S.OpticsFunction != nullptr)) ||
        (S.OpticsFunction && !S.OpticsFunction->GetExpressionCollection().Expressions.IsEmpty()) ||
        (P.Normal.IsSet() && !P.bHasTangents))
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
        !InitTexture(P.Optics,S.Optics,S.bAllowUnregisteredPackages))
    {
        Error=TEXT("Could not initialize a staging texture");
        return false;
    }
    UTexture2D* Textures[]{S.BaseColor,S.Normal,S.ORM,S.Optics};
    if (!FinishNativeTextures(MakeArrayView(Textures), Error, S.bAllowUnregisteredPackages))
        return false;
    if (S.OpticsFunction && !BuildOpticsFunction(S.OpticsFunction))
    {
        Error=TEXT("Could not build the native angular-opacity function");
        return false;
    }

    const ReachinOpenPbrSurface& M=P.Surface;
    UMaterial* Mat=S.Master;
    Mat->MaterialDomain=MD_Surface;
    Mat->BlendMode=BLEND_Translucent;
    Mat->TwoSided=true;
    Mat->bTangentSpaceNormal=true;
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
    const float F0=DielectricF0(M);
    const FPort Aniso=G.Scalar(TEXT("Reachin_Anisotropy"),
        P.bHasTangents ? M.specular_roughness_anisotropy : 0.0f);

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
    Receipt.Limitations.Add(TEXT("Unsupported: physical yarn directional scattering; exact OpenPBR base diffuse roughness, coat tint/IOR/anisotropy/darkening; advanced micro normal/tiling, bump/displacement and dynamic deformation. ORM AO may be ignored by translucent host; no fake darkening."));
    Receipt.Limitations.Add(TEXT("Native transparency and anisotropy are host approximations; mesh section/object sort still applies. Reference textures use uncompressed single-mip sampling; minification/production filtered mip behavior is unverified. No true layered transmittance or calibrated visual equivalence claimed."));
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
