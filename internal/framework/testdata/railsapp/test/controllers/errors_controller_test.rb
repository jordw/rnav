class ErrorsControllerTest < ActionDispatch::IntegrationTest
  test "JS error pages" do
    get "/?f=js"
    assert_response :success
  end
end
