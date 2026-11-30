// 还原 AVC444 的两路 NV12 图像，并保持更新区域以外的桌面内容。
Texture2D<float> luma : register(t0);
Texture2D<float2> chroma : register(t1);
Texture2D<float4> baseView : register(t2);

// 无顶点缓冲的全屏三角形。
float4 vertex(uint id : SV_VertexID) : SV_Position {
    return float4(id == 1 ? 3 : -1, id == 2 ? -3 : 1, 0, 1);
}

// 按 RDPGFX 全范围系数换算。
float4 rgb(float y, float2 uv) {
    uv -= 128.0 / 255.0;
    return float4(saturate(y + float3(403.0 * uv.y, -48.0 * uv.x - 120.0 * uv.y, 475.0 * uv.x) / 256.0), 1);
}

struct MainResult {
    float4 color : SV_Target0;
    float4 base : SV_Target1;
};

// 写入主画面并缓存 Y 与 2×2 平均色度。
MainResult mainView(float4 position : SV_Position) {
    uint2 p = uint2(position.xy);
    float y = luma.Load(int3(p, 0));
    float2 uv = chroma.Load(int3(p / 2, 0));
    MainResult result;
    result.color = rgb(y, uv);
    result.base = float4(y, uv, 1);
    return result;
}

// 读取第一版色度子帧中的三个独立样本。
float2 sampleV1(uint2 p, uint2 sourceSize, float2 average) {
    uint row = (p.y & ~15u) + ((p.y & 15u) / 2);
    float2 oddRow = row + 8 < sourceSize.y
        ? float2(luma.Load(int3(p.x, row, 0)), luma.Load(int3(p.x, row + 8, 0)))
        : average;
    return (p.y & 1) == 0 ? chroma.Load(int3(p / 2, 0)) : oddRow;
}

// 读取第二版色度子帧中的三个独立样本。
float2 sampleV2(uint2 p, uint packedWidth) {
    float2 oddColumn = float2(luma.Load(int3(p.x / 2, p.y, 0)), luma.Load(int3(packedWidth / 2 + p.x / 2, p.y, 0)));
    float2 u = chroma.Load(int3(p.x / 4, p.y / 2, 0));
    float2 v = chroma.Load(int3(packedWidth / 4 + p.x / 4, p.y / 2, 0));
    float2 evenColumn = (p.x & 2) == 0 ? float2(u.x, v.x) : float2(u.y, v.y);
    return (p.x & 1) != 0 ? oddColumn : evenColumn;
}

// 还原偶数行列交点的色度并滤掉量化噪声。
float2 reconstruct(float2 average, float2 right, float2 below, float2 diagonal) {
    float2 recovered = saturate(4 * average - right - below - diagonal);
    return lerp(average, recovered, step(30.0 / 255.0, abs(recovered - average)));
}

// 输出对应色度布局的完整 RGB 像素。
float4 auxView(uint2 p, bool secondVersion) {
    float4 base = baseView.Load(int3(p, 0));
    if (base.a == 0) {
        discard;
    }
    uint2 sourceSize;
    luma.GetDimensions(sourceSize.x, sourceSize.y);
    uint2 surfaceSize;
    baseView.GetDimensions(surfaceSize.x, surfaceSize.y);
    uint packedWidth = min((surfaceSize.x + 31u) & ~31u, sourceSize.x);
    float2 uv = base.yz;
    if (((p.x | p.y) & 1) != 0) {
        uv = secondVersion ? sampleV2(p, packedWidth) : sampleV1(p, sourceSize, uv);
    } else if (p.x + 1 < sourceSize.x && p.y + 1 < sourceSize.y) {
        uint2 right = p + uint2(1, 0);
        uint2 below = p + uint2(0, 1);
        uint2 diagonal = p + 1;
        uv = secondVersion
            ? reconstruct(uv, sampleV2(right, packedWidth), sampleV2(below, packedWidth), sampleV2(diagonal, packedWidth))
            : reconstruct(uv, sampleV1(right, sourceSize, uv), sampleV1(below, sourceSize, uv), sampleV1(diagonal, sourceSize, uv));
    }
    return rgb(base.x, uv);
}

// 选择协议版本；编译器静态移除未使用的布局。
float4 auxV1(float4 position : SV_Position) : SV_Target {
    return auxView(uint2(position.xy), false);
}

float4 auxV2(float4 position : SV_Position) : SV_Target {
    return auxView(uint2(position.xy), true);
}
