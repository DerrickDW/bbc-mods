// Skyrim OCum Ascended 3D Glossy Cum Mesh & Splatter Shaders (SM 5.0 DXBC)

cbuffer FrameCB : register(b0) {
    row_major float4x4 gViewProj;
    float4 gCamPos;       // xyz = world cam pos, w = time_s
    float4 gLightDir;     // xyz = normalized sun/key light dir, w = ambient
};

Texture2D gTexDrops   : register(t0); // CumDrops4x4.dds (4x4 droplets)
Texture2D gTexSplash  : register(t1); // DecalCumSplash.dds (2x2 splatters)
Texture2D gTexSplashN : register(t2); // DecalCumSplash_n.dds (normal map)
SamplerState gSamp    : register(s0);

// ============================================================================
// 1. 3D Sculpted OCum Glob / Rope Mesh (`DropL`, `DropM`, `DropS`)
// ============================================================================

struct MeshVSIn {
    float3 pos   : POSITION;
    float3 norm  : NORMAL;
    float2 uv    : TEXCOORD0;
    float4 row0  : TEXCOORD1; // world X-row + tx
    float4 row1  : TEXCOORD2; // world Y-row + ty
    float4 row2  : TEXCOORD3; // world Z-row + tz
    float4 param : TEXCOORD4; // x = alpha, y = gloss, z = warm_tint, w = unused
};

struct MeshVSOut {
    float4 svPos  : SV_POSITION;
    float3 wPos   : TEXCOORD0;
    float3 wNorm  : TEXCOORD1;
    float4 param  : TEXCOORD2;
};

MeshVSOut vs_mesh(MeshVSIn v) {
    MeshVSOut o;
    float3 wp;
    wp.x = dot(v.row0.xyz, v.pos) + v.row0.w;
    wp.y = dot(v.row1.xyz, v.pos) + v.row1.w;
    wp.z = dot(v.row2.xyz, v.pos) + v.row2.w;

    float3 wn;
    wn.x = dot(v.row0.xyz, v.norm);
    wn.y = dot(v.row1.xyz, v.norm);
    wn.z = dot(v.row2.xyz, v.norm);

    o.svPos = mul(float4(wp, 1.0), gViewProj);
    o.wPos  = wp;
    o.wNorm = wn;
    o.param = v.param;
    return o;
}

float4 ps_mesh(MeshVSOut i) : SV_TARGET {
    float3 N = normalize(i.wNorm);
    float3 V = normalize(gCamPos.xyz - i.wPos);
    float3 L = normalize(gLightDir.xyz);
    // Secondary soft camera-side fill so indoor/night scenes stay rich & glossy
    float3 L2 = normalize(V * 0.70 + float3(0.25, 0.15, 0.65));

    // Wrap diffuse + hemisphere sky/bounce fill (thick creamy pearl-white, never harsh black)
    float ndl1 = saturate(dot(N, L) * 0.55 + 0.45);
    float ndl2 = saturate(dot(N, L2) * 0.50 + 0.50);
    float hemi = lerp(0.76, 1.00, N.z * 0.5 + 0.5);
    float diff = lerp(ndl1, ndl2, 0.35) * hemi;

    // Creamy opaque milky albedo with subtle warm subsurface scattering in shadow side
    float3 shadowCol = float3(0.84, 0.82, 0.77);
    float3 litCol    = float3(0.99, 0.985, 0.955);
    float3 baseCol   = lerp(shadowCol, litCol, diff);

    // Dual-lobe wet glossy specular (sharp wet pinpoint + broad milky sheen)
    float3 H1 = normalize(L + V);
    float3 H2 = normalize(L2 + V);
    float specSharp = pow(saturate(dot(N, H1)), 64.0) * 0.70 + pow(saturate(dot(N, H2)), 48.0) * 0.45;
    float specBroad = pow(saturate(dot(N, H1)), 14.0) * 0.18;
    float fresnel   = pow(1.0 - saturate(dot(N, V)), 3.2);

    float gloss = i.param.y;
    float3 col = baseCol + float3(1.0, 0.995, 0.98) * ((specSharp + specBroad) * gloss + fresnel * 0.22);
    float alpha = saturate(i.param.x * (0.90 + 0.10 * fresnel));
    return float4(saturate(col), alpha);
}

// ============================================================================
// 2. OCum 3D Droplets (`CumDrops4x4`) & Surface-Aligned Splatters (`DecalCumSplash`)
// ============================================================================

struct SpriteVSIn {
    uint   vid    : SV_VertexID;
    float4 cScale : TEXCOORD0; // xyz = center world, w = half_w
    float4 axisU  : TEXCOORD1; // xyz = world right axis, w = half_h
    float4 axisV  : TEXCOORD2; // xyz = world up axis, w = alpha
    float4 uvRect : TEXCOORD3; // xy = uv_min, zw = uv_size
    float4 meta   : TEXCOORD4; // x = kind (0=drops, 1=splash), y = gloss, z = pad, w = pad
};

struct SpriteVSOut {
    float4 svPos : SV_POSITION;
    float2 uv    : TEXCOORD0;
    float3 wPos  : TEXCOORD1;
    float3 wNorm : TEXCOORD2;
    float3 wTan  : TEXCOORD3;
    float3 wBitan: TEXCOORD4;
    float4 meta  : TEXCOORD5; // x = kind, y = gloss, z = alpha, w = 0
};

static const float2 kQuadPos[6] = {
    float2(-1.0, -1.0), float2(-1.0,  1.0), float2( 1.0,  1.0),
    float2(-1.0, -1.0), float2( 1.0,  1.0), float2( 1.0, -1.0),
};
static const float2 kQuadUV[6] = {
    float2(0.0, 1.0), float2(0.0, 0.0), float2(1.0, 0.0),
    float2(0.0, 1.0), float2(1.0, 0.0), float2(1.0, 1.0),
};

SpriteVSOut vs_sprite(SpriteVSIn i) {
    SpriteVSOut o;
    uint ci = i.vid % 6;
    float2 qp = kQuadPos[ci];
    float2 qu = kQuadUV[ci];

    float3 u = i.axisU.xyz;
    float3 v = i.axisV.xyz;
    float3 wp = i.cScale.xyz + u * (qp.x * i.cScale.w) + v * (qp.y * i.axisU.w);
    float3 wn = normalize(cross(u, v));
    if (i.meta.x > 1.5) {
        // One actual skin triangle. Collapse the second triangle of the quad.
        float2 st = ci == 1 ? float2(1,0) : (ci == 2 ? float2(0,1) : float2(0,0));
        float2 du = i.uvRect.zw-i.uvRect.xy;
        float2 dv = float2(i.cScale.w,i.axisU.w)-i.uvRect.xy;
        float signUV = du.x*dv.y-du.y*dv.x < 0 ? -1 : 1;
        o.svPos=mul(float4(i.cScale.xyz+u*st.x+v*st.y,1),gViewProj);
        o.wPos=i.cScale.xyz+u*st.x+v*st.y;
        o.wNorm=wn*i.meta.w;
        o.wTan=normalize((u*dv.y-v*du.y)*signUV);
        o.wBitan=normalize((u*dv.x-v*du.x)*signUV);
        o.uv=i.uvRect.xy+du*st.x+dv*st.y;
        o.meta=float4(2,1,i.axisV.w,i.meta.z);
        return o;
    }
    if (i.meta.x > 0.5) {
        float3 m = float3(i.cScale.w, i.axisU.w, i.meta.z);
        wp = i.cScale.xyz + u*qu.x + v*qu.y + m*(qu.x*qu.y);
        u += m*qu.y;
        v += m*qu.x;
        wn = normalize(cross(u,v))*i.meta.w;
        v = -v;
    }

    o.svPos  = mul(float4(wp, 1.0), gViewProj);
    o.uv     = i.uvRect.xy + qu * i.uvRect.zw;
    o.wPos   = wp;
    o.wNorm  = wn;
    o.wTan   = normalize(u);
    o.wBitan = normalize(v);
    o.meta   = float4(i.meta.x, i.meta.y, i.axisV.w, 0.0);
    return o;
}

float4 ps_sprite(SpriteVSOut i) : SV_TARGET {
    float kind  = i.meta.x;
    float gloss = i.meta.y;
    float aMult = i.meta.z;

    float3 V = normalize(gCamPos.xyz - i.wPos);
    float3 L = normalize(gLightDir.xyz);
    float3 L2 = normalize(V * 0.72 + float3(0.20, 0.15, 0.65));

    if (kind < 0.5) {
        // CumDrops4x4.dds: crisp shaded opaque white droplet sprite
        float4 tex = gTexDrops.Sample(gSamp, i.uv);
        // Boost alpha curve slightly so small droplets stay thick and readable
        float a = saturate(pow(max(tex.a, 0.0), 0.65) * 1.15) * aMult;
        if (a < 0.02) discard;
        float3 col = lerp(float3(0.86, 0.85, 0.81), float3(1.0, 0.99, 0.96), tex.r);
        return float4(col, a);
    } else {
        // DecalCumSplash.dds + DecalCumSplash_n.dds: thick glossy milky landing splatter
        if(kind>1.5) {
            clip(min(i.uv,1.0-i.uv));
            float2 cell=float2(fmod(round(i.meta.w),2.0),floor(round(i.meta.w)*0.5));
            i.uv=0.5*(cell+clamp(i.uv,0.004,0.996));
        }
        float4 tex = gTexSplash.Sample(gSamp, i.uv);
        float3 nSample = gTexSplashN.Sample(gSamp, i.uv).xyz * 2.0 - 1.0;
        // Soft creamy splatter alpha (OCum's DecalCumSplash has nice irregular splatter edges)
        float a = saturate(smoothstep(0.06, 0.78, tex.a) * 0.76) * aMult;
        if (a < 0.02) discard;

        float3 N = normalize(i.wNorm);
        a *= smoothstep(0.0, 0.32, dot(N,V));
        float3 perturbed = normalize(
            N + i.wTan * (nSample.x * 0.65) + i.wBitan * (nSample.y * 0.65)
        );
        float ndl = saturate(dot(perturbed, L) * 0.5 + 0.5);
        float ndl2 = saturate(dot(perturbed, L2) * 0.5 + 0.5);
        float3 H1 = normalize(L + V);
        float3 H2 = normalize(L2 + V);
        float spec = pow(saturate(dot(perturbed, H1)), 52.0) * 0.65
                   + pow(saturate(dot(perturbed, H2)), 36.0) * 0.45;
        float fres = pow(1.0 - saturate(dot(perturbed, V)), 2.8) * 0.20;

        float3 cream = lerp(float3(0.32, 0.29, 0.26), float3(0.89, 0.865, 0.81), lerp(ndl, ndl2, 0.4));
        float3 col = cream * lerp(0.92, 1.0, tex.r) + float3(1.0, 0.995, 0.98) * (spec * gloss + fres);
        return float4(saturate(col), a);
    }
}
